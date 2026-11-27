use eframe::egui::{self, Color32, RichText};

use crate::{
    app::{Annotation, App, ChartRange, ChartValue, ColorMode, Fields, RunMode, Sensor, Threshold},
    ui::{
        chart::draw_trend,
        theme::{self, brand_button, deep_green},
    },
    worker::Command,
};

impl App {
    pub(super) fn show_workspace(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("Experiment");
            ui.separator();
            let state = match self.run_mode {
                Some(RunMode::Read) => "Live data",
                Some(RunMode::Acquire) => "Recording",
                None => "Ready",
            };
            ui.label(RichText::new(state).color(deep_green()).strong());
            if let Some(bus) = &self.scan_port {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(bus);
                });
            }
        });
        ui.separator();

        if self.sensors.is_empty() {
            ui.vertical_centered(|ui| {
                ui.add_space(theme::spacing::XL);
                ui.heading(if self.scanning { "Scanning the sensor bus" } else if self.message.starts_with("No sensor detected") { "No sensors detected" } else { "Ready to connect" });
                ui.add_space(theme::spacing::SM);
                ui.label("Choose a serial port and baud rate above, then scan for soil sensors.");
                ui.label("When sensors appear, select measurements and start a live read or CSV acquisition.");
                if self.scanning {
                    ui.add_space(theme::spacing::MD);
                    ui.spinner();
                    ui.label(format!("Address {} of 254", self.scan_progress));
                }
            });
            return;
        }

        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.heading("Current readings");
            let selected_count = self.sensors.iter().filter(|sensor| sensor.selected).count();
            if selected_count == 0 {
                ui.label("Select one or more sensors from the sidebar.");
            } else {
                let selected: Vec<_> = self.sensors.iter().filter(|sensor| sensor.selected).collect();
                let available = ui.available_width().max(240.0);
                let gap = theme::spacing::MD;
                let min_card_width = 270.0;
                let columns = (((available + gap) / (min_card_width + gap)).floor() as usize)
                    .max(1)
                    .min(selected.len())
                    .min(4);
                let card_width = (available - gap * columns.saturating_sub(1) as f32) / columns as f32;
                let card_height = 164.0;
                let colors = [self.moisture_color, self.temperature_color, self.ec_color, self.salinity_color, self.tds_color];
                egui::Grid::new("sensor_reading_cards")
                    .num_columns(columns)
                    .spacing(egui::vec2(gap, gap))
                    .show(ui, |ui| {
                        for (index, sensor) in selected.iter().enumerate() {
                            ui.allocate_ui_with_layout(
                                egui::vec2(card_width, card_height),
                                egui::Layout::top_down(egui::Align::Min),
                                |cell| show_sensor_card(
                                    cell,
                                    sensor,
                                    SensorCardOptions {
                                        fields: self.fields,
                                        color_mode: self.color_mode,
                                        value_colors: colors,
                                        is_running: self.run_mode.is_some(),
                                        poll_interval_ms: self.poll_interval_ms,
                                        size: egui::vec2(card_width, card_height),
                                    },
                                ),
                            );
                            if (index + 1) % columns == 0 {
                                ui.end_row();
                            }
                        }
                    });
            }

            egui::CollapsingHeader::new("Measurement note")
                .default_open(false)
                .show(ui, |ui| {
                    ui.label("The manual recommends soil moisture above about 20% for representative soil conductivity readings. Shade the sensor from direct sunlight to reduce heating that can affect temperature readings.");
                });

            ui.add_space(theme::spacing::SM);
            if self.fields.moisture || self.fields.temperature || self.fields.ec {
                self.show_annotation_controls(ui);
                self.show_threshold_controls(ui);
                ui.horizontal(|ui| {
                    ui.heading("Graph");
                    egui::ComboBox::from_id_salt("chart_value")
                        .selected_text(chart_value_name(self.chart_value))
                        .show_ui(ui, |ui| {
                            if self.fields.moisture {
                                ui.selectable_value(&mut self.chart_value, ChartValue::Moisture, "Moisture (%)");
                            }
                            if self.fields.temperature {
                                ui.selectable_value(&mut self.chart_value, ChartValue::Temperature, "Temperature (°C)");
                            }
                            if self.fields.ec {
                                ui.selectable_value(&mut self.chart_value, ChartValue::Ec, "Conductivity (µS/cm)");
                            }
                        });
                    egui::ComboBox::from_id_salt("chart_range")
                        .selected_text(self.chart_range.label())
                        .show_ui(ui, |ui| {
                            for range in [
                                ChartRange::TwoMinutes,
                                ChartRange::FiveMinutes,
                                ChartRange::TenMinutes,
                                ChartRange::ThirtyMinutes,
                                ChartRange::OneHour,
                                ChartRange::AllTime,
                            ] {
                                ui.selectable_value(&mut self.chart_range, range, range.label());
                            }
                        });
                });
                let show_annotation_help = self
                    .graph_help_until
                    .is_some_and(|until| std::time::Instant::now() < until);
                let interaction = draw_trend(
                    ui,
                    &self.sensors,
                    self.chart_value,
                    self.chart_range,
                    &self.annotations,
                    &self.thresholds,
                    show_annotation_help,
                );
                if let Some(pointer) = interaction.pointer {
                    let now = std::time::Instant::now();
                    if self.graph_hover_since.is_none() {
                        self.graph_hover_since = Some(now);
                        self.graph_help_dismissed_for_hover = false;
                    }
                    let hover_since = self.graph_hover_since.unwrap_or(now);
                    if interaction.right_clicked {
                        self.annotation_popup_position = Some(pointer + egui::vec2(8.0, 8.0));
                        self.annotation_popup_time = interaction.time;
                        self.graph_help_until = None;
                        self.graph_help_dismissed_for_hover = true;
                    } else if !self.graph_help_dismissed_for_hover
                        && self.graph_help_until.is_none()
                        && now.saturating_duration_since(hover_since)
                            >= std::time::Duration::from_secs(5)
                    {
                        self.graph_help_until = Some(now + std::time::Duration::from_secs(60));
                    }
                    if self.graph_help_until.is_some_and(|until| now >= until) {
                        self.graph_help_until = None;
                        self.graph_help_dismissed_for_hover = true;
                    }
                } else {
                    self.graph_hover_since = None;
                    self.graph_help_until = None;
                    self.graph_help_dismissed_for_hover = false;
                }
            } else {
                ui.label("Trend charts are available for moisture, temperature, and conductivity.");
                self.graph_hover_since = None;
                self.graph_help_until = None;
                self.graph_help_dismissed_for_hover = false;
            }

            ui.add_space(theme::spacing::SM);
            ui.heading("Data table");
            egui::Grid::new("readings_table")
                .striped(true)
                .min_col_width(90.0)
                .show(ui, |ui| {
                    ui.strong("Sensor");
                    ui.strong("Address");
                    if self.fields.moisture {
                        ui.strong("Moisture (%)");
                    }
                    if self.fields.temperature {
                        ui.strong("Temperature (°C)");
                    }
                    if self.fields.ec {
                        ui.strong("Conductivity (µS/cm)");
                    }
                    if self.fields.salinity {
                        ui.strong("Salinity (raw)");
                    }
                    if self.fields.tds {
                        ui.strong("TDS (raw)");
                    }
                    ui.strong("Last response");
                    ui.end_row();
                    for sensor in self.sensors.iter().filter(|sensor| sensor.selected) {
                        ui.label(RichText::new(&sensor.name).color(sensor.color));
                        ui.label(format!("0x{:02X}", sensor.address));
                        if self.fields.moisture {
                            ui.label(
                                sensor
                                    .moisture
                                    .map(|v| format!("{v:.1}"))
                                    .unwrap_or_else(|| "—".into()),
                            );
                        }
                        if self.fields.temperature {
                            ui.label(
                                sensor
                                    .temperature
                                    .map(|v| format!("{v:.1}"))
                                    .unwrap_or_else(|| "—".into()),
                            );
                        }
                        if self.fields.ec {
                            ui.label(
                                sensor
                                    .ec
                                    .map(|v| v.to_string())
                                    .unwrap_or_else(|| "—".into()),
                            );
                        }
                        if self.fields.salinity {
                            ui.label(sensor.salinity.map(|v| v.to_string()).unwrap_or_else(|| "—".into()));
                        }
                        if self.fields.tds {
                            ui.label(sensor.tds.map(|v| v.to_string()).unwrap_or_else(|| "—".into()));
                        }
                        ui.label(
                            sensor
                                .last_read
                                .map(|at| format!("{} s ago", at.elapsed().as_secs()))
                                .unwrap_or_else(|| "Not read".into()),
                        );
                        ui.end_row();
                    }
                });
        });
        self.show_annotation_popup(ui.ctx());
    }

    pub(super) fn show_sensor_settings(&mut self, ctx: &egui::Context) {
        if let Some(address) = self.settings_address {
            let mut open = true;
            egui::Window::new(format!("Sensor settings · 0x{address:02X}"))
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .default_width(360.0)
                .show(ctx, |ui| {
                    ui.label("Calibration values and derived-value coefficients");
                    ui.add_space(theme::spacing::SM);
                    egui::Grid::new("sensor_calibration_grid").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                        ui.label("Temperature");
                        ui.add_enabled(!self.calibration_busy, egui::TextEdit::singleline(&mut self.calibration_temperature).desired_width(120.0));
                        ui.label("°C"); ui.end_row();
                        ui.label("Soil moisture");
                        ui.add_enabled(!self.calibration_busy, egui::TextEdit::singleline(&mut self.calibration_moisture).desired_width(120.0));
                        ui.label("%"); ui.end_row();
                        ui.label("Conductivity");
                        ui.add_enabled(!self.calibration_busy, egui::TextEdit::singleline(&mut self.calibration_ec).desired_width(120.0));
                        ui.label("µS/cm"); ui.end_row();
                        ui.separator(); ui.separator(); ui.end_row();
                        ui.label("EC temperature coefficient");
                        ui.add_enabled(!self.calibration_busy, egui::TextEdit::singleline(&mut self.coefficient_ec).desired_width(120.0));
                        ui.label("% (0–10)"); ui.end_row();
                        ui.label("Salinity coefficient");
                        ui.add_enabled(!self.calibration_busy, egui::TextEdit::singleline(&mut self.coefficient_salinity).desired_width(120.0));
                        ui.label("factor (0–1)"); ui.end_row();
                        ui.label("TDS coefficient");
                        ui.add_enabled(!self.calibration_busy, egui::TextEdit::singleline(&mut self.coefficient_tds).desired_width(120.0));
                        ui.label("factor (0–1)"); ui.end_row();
                    });
                    ui.add_space(theme::spacing::SM);
                    ui.small("Calibration: temperature/moisture use tenths; conductivity is an integer. Coefficient defaults: EC 0.0%, salinity 0.55, TDS 0.50.");
                    ui.label(RichText::new(&self.calibration_message).color(theme::muted_text()));
                    ui.horizontal(|ui| {
                        let can_save = !self.calibration_busy;
                        if ui.add_enabled(can_save, brand_button("Save settings")).clicked() {
                            match sensor_settings_values(&self.calibration_temperature, &self.calibration_moisture, &self.calibration_ec, &self.coefficient_ec, &self.coefficient_salinity, &self.coefficient_tds) {
                                Ok(values) => {
                                    self.calibration_busy = true;
                                    self.calibration_message = "Saving values and verifying sensor response…".into();
                                    let _ = self.tx.send(Command::SaveSensorSettings(address, values));
                                }
                                Err(error) => self.calibration_message = error,
                            }
                        }
                        if ui.add_enabled(!self.calibration_busy, egui::Button::new("Close")).clicked() {
                            self.settings_address = None;
                        }
                    });
                });
            if !open && !self.calibration_busy {
                self.settings_address = None;
            }
        }
    }
}

impl App {
    fn show_annotation_controls(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new(format!("Annotations · {}", self.annotations.len()))
            .default_open(false)
            .show(ui, |ui| {
                ui.label("Right-click the graph at the time you want to annotate.");
                let mut remove = None;
                for (index, annotation) in self.annotations.iter().enumerate().rev().take(12) {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("● {}", annotation.category))
                                .color(annotation.color)
                                .strong(),
                        );
                        ui.label(&annotation.note);
                        let elapsed = self
                            .experiment_started
                            .map(|start| annotation.at.saturating_duration_since(start).as_secs())
                            .unwrap_or(0);
                        ui.label(
                            RichText::new(format!("T+{:02}:{:02}", elapsed / 60, elapsed % 60))
                                .color(theme::muted_text()),
                        );
                        if ui
                            .small_button("×")
                            .on_hover_text("Remove annotation")
                            .clicked()
                        {
                            remove = Some(index);
                        }
                    });
                }
                if let Some(index) = remove {
                    self.annotations.remove(index);
                }
            });
    }

    fn show_annotation_popup(&mut self, ctx: &egui::Context) {
        let (Some(position), Some(at)) =
            (self.annotation_popup_position, self.annotation_popup_time)
        else {
            return;
        };
        let mut open = true;
        egui::Window::new("Add graph annotation")
            .id(egui::Id::new("graph_annotation_popup"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .fixed_pos(position)
            .default_width(320.0)
            .show(ctx, |ui| {
                if self.annotation_categories.is_empty() {
                    ui.label("Create a category to continue.");
                } else {
                    egui::ComboBox::from_id_salt("annotation_popup_category")
                        .selected_text(
                            self.annotation_categories
                                .get(self.selected_annotation_category)
                                .map(|category| category.name.as_str())
                                .unwrap_or("Select category"),
                        )
                        .show_ui(ui, |ui| {
                            for (index, category) in self.annotation_categories.iter().enumerate() {
                                ui.selectable_value(
                                    &mut self.selected_annotation_category,
                                    index,
                                    &category.name,
                                );
                            }
                        });
                    ui.add(
                        egui::TextEdit::multiline(&mut self.annotation_note_draft)
                            .hint_text("What happened at this time?")
                            .desired_rows(3)
                            .desired_width(300.0),
                    );
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(
                                !self.annotation_note_draft.trim().is_empty(),
                                brand_button("Add annotation"),
                            )
                            .clicked()
                        {
                            let category =
                                &self.annotation_categories[self.selected_annotation_category];
                            self.annotations.push(Annotation {
                                at,
                                category: category.name.clone(),
                                note: self.annotation_note_draft.trim().to_string(),
                                color: category.color,
                            });
                            self.annotation_note_draft.clear();
                            self.annotation_popup_position = None;
                            self.annotation_popup_time = None;
                        }
                        if ui.button("Cancel").clicked() {
                            self.annotation_popup_position = None;
                            self.annotation_popup_time = None;
                        }
                    });
                }
                ui.separator();
                ui.strong("Create category");
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.annotation_new_category_draft)
                            .hint_text("Category name")
                            .desired_width(180.0),
                    );
                    ui.color_edit_button_srgba(&mut self.annotation_new_category_color);
                    if ui
                        .add_enabled(
                            !self.annotation_new_category_draft.trim().is_empty(),
                            egui::Button::new("Create"),
                        )
                        .clicked()
                    {
                        let name = self.annotation_new_category_draft.trim().to_string();
                        if !self
                            .annotation_categories
                            .iter()
                            .any(|category| category.name.eq_ignore_ascii_case(&name))
                        {
                            self.annotation_categories
                                .push(crate::app::AnnotationCategory {
                                    name,
                                    color: self.annotation_new_category_color,
                                });
                            self.selected_annotation_category =
                                self.annotation_categories.len() - 1;
                        }
                        self.annotation_new_category_draft.clear();
                    }
                });
            });
        if !open {
            self.annotation_popup_position = None;
            self.annotation_popup_time = None;
        }
    }

    fn show_threshold_controls(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new(format!("Graph thresholds · {}", self.thresholds.len()))
            .default_open(false)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.threshold_label_draft)
                            .hint_text("Label")
                            .desired_width(120.0),
                    );
                    egui::ComboBox::from_id_salt("threshold_measurement")
                        .selected_text(chart_value_name(self.threshold_measurement_draft))
                        .show_ui(ui, |ui| {
                            for value in [
                                ChartValue::Moisture,
                                ChartValue::Temperature,
                                ChartValue::Ec,
                            ] {
                                ui.selectable_value(
                                    &mut self.threshold_measurement_draft,
                                    value,
                                    chart_value_name(value),
                                );
                            }
                        });
                    ui.add(
                        egui::TextEdit::singleline(&mut self.threshold_value_draft)
                            .hint_text("Value")
                            .desired_width(90.0),
                    );
                    ui.color_edit_button_srgba(&mut self.threshold_color_draft);
                    if ui
                        .add_enabled(
                            !self.threshold_value_draft.trim().is_empty(),
                            egui::Button::new("Add line"),
                        )
                        .clicked()
                    {
                        if let Ok(value) = self.threshold_value_draft.trim().parse::<f32>() {
                            if value.is_finite() {
                                let label = if self.threshold_label_draft.trim().is_empty() {
                                    format!("Threshold {}", self.thresholds.len() + 1)
                                } else {
                                    self.threshold_label_draft.trim().to_string()
                                };
                                self.thresholds.push(Threshold {
                                    label: label.clone(),
                                    value,
                                    measurement: self.threshold_measurement_draft,
                                    color: self.threshold_color_draft,
                                    visible: true,
                                    auto: false,
                                    auto_message: format!("{label} reached threshold"),
                                    last_met_sensors: Default::default(),
                                });
                                self.threshold_label_draft.clear();
                                self.threshold_value_draft.clear();
                            }
                        }
                    }
                });
                let mut remove = Vec::new();
                for (index, threshold) in self.thresholds.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut threshold.visible, "");
                        ui.label(RichText::new("━━").color(threshold.color));
                        ui.checkbox(&mut threshold.auto, "Auto")
                            .on_hover_text("Create an annotation for each selected sensor when it first reaches or rises above this line. It rearms after the value falls below.");
                        ui.label(format!(
                            "{} · {} · {}",
                            threshold.label,
                            chart_value_name(threshold.measurement),
                            threshold.value
                        ));
                        if threshold.measurement != self.chart_value {
                            ui.label(
                                RichText::new("(hidden for current graph)")
                                    .color(theme::muted_text())
                                    .small(),
                            );
                        }
                        if ui.small_button("×").clicked() {
                            remove.push(index);
                        }
                    });
                    if threshold.auto {
                        ui.add(egui::TextEdit::singleline(&mut threshold.auto_message)
                            .hint_text("Automatic annotation message when value reaches threshold")
                            .desired_width(ui.available_width()));
                        ui.label(RichText::new("Triggers once when a sensor reaches or rises above this value; rearms after it falls below.").color(theme::muted_text()).small());
                    }
                }
                for index in remove.into_iter().rev() {
                    self.thresholds.remove(index);
                }
            });
    }
}

struct SensorCardOptions {
    fields: Fields,
    color_mode: ColorMode,
    value_colors: [Color32; 5],
    is_running: bool,
    poll_interval_ms: u64,
    size: egui::Vec2,
}

fn show_sensor_card(ui: &mut egui::Ui, sensor: &Sensor, options: SensorCardOptions) {
    let (status, status_color) =
        sensor_status(sensor, options.is_running, options.poll_interval_ms);
    let card = egui::Frame::none()
        .fill(Color32::WHITE)
        .stroke(egui::Stroke::new(1.0_f32, theme::border()))
        .rounding(egui::Rounding::same(theme::CORNER_RADIUS))
        .inner_margin(egui::Margin::symmetric(
            theme::spacing::MD,
            theme::spacing::SM,
        ))
        .show(ui, |card| {
            card.set_min_size(options.size - egui::vec2(26.0, 20.0));
            card.horizontal(|ui| {
                ui.label(RichText::new("●").color(sensor.color).strong());
                ui.strong(&sensor.name);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("0x{:02X}", sensor.address))
                            .color(theme::muted_text()),
                    );
                });
            });
            card.separator();
            let metrics = sensor_metrics(
                sensor,
                options.fields,
                options.color_mode,
                options.value_colors,
            );
            card.horizontal_wrapped(|ui| {
                for (title, value, color) in metrics {
                    ui.allocate_ui_with_layout(
                        egui::vec2(82.0, 44.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |metric| {
                            metric.label(RichText::new(title).color(theme::muted_text()).small());
                            metric.label(
                                RichText::new(value)
                                    .size(theme::FONT_VALUE)
                                    .strong()
                                    .color(color),
                            );
                        },
                    );
                }
            });
            card.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("●").color(status_color));
                    ui.label(RichText::new(status).color(status_color).strong());
                });
            });
        });
    let rect = card.response.rect;
    let strip = egui::Rect::from_min_max(
        egui::pos2(rect.left(), rect.top() + theme::CORNER_RADIUS),
        egui::pos2(rect.left() + 4.0, rect.bottom() - theme::CORNER_RADIUS),
    );
    ui.painter().rect_filled(strip, 0.0, sensor.color);
}

fn sensor_metrics(
    sensor: &Sensor,
    fields: Fields,
    color_mode: ColorMode,
    colors: [Color32; 5],
) -> Vec<(&'static str, String, Color32)> {
    let sensor_color = sensor.color;
    let color = |index| {
        if color_mode == ColorMode::Sensor {
            sensor_color
        } else {
            colors[index]
        }
    };
    let mut metrics = Vec::new();
    if fields.moisture {
        metrics.push((
            "Moisture (%)",
            sensor
                .moisture
                .map(|v| format!("{v:.1}"))
                .unwrap_or_else(|| "—".into()),
            color(0),
        ));
    }
    if fields.temperature {
        metrics.push((
            "Temp (°C)",
            sensor
                .temperature
                .map(|v| format!("{v:.1}"))
                .unwrap_or_else(|| "—".into()),
            color(1),
        ));
    }
    if fields.ec {
        metrics.push((
            "EC (µS/cm)",
            sensor
                .ec
                .map(|v| v.to_string())
                .unwrap_or_else(|| "—".into()),
            color(2),
        ));
    }
    if fields.salinity {
        metrics.push((
            "Salinity",
            sensor
                .salinity
                .map(|v| v.to_string())
                .unwrap_or_else(|| "—".into()),
            color(3),
        ));
    }
    if fields.tds {
        metrics.push((
            "TDS",
            sensor
                .tds
                .map(|v| v.to_string())
                .unwrap_or_else(|| "—".into()),
            color(4),
        ));
    }
    metrics
}

fn sensor_status(
    sensor: &Sensor,
    is_running: bool,
    poll_interval_ms: u64,
) -> (&'static str, Color32) {
    if sensor.status == "No response" {
        return ("Timeout", theme::danger());
    }
    if sensor.status != "Ready" && sensor.status != "Online" {
        return ("Error", theme::danger());
    }
    if sensor.last_read.is_some_and(|at| {
        at.elapsed()
            > std::time::Duration::from_millis(poll_interval_ms.saturating_mul(3).max(3_000))
    }) {
        return ("Stale", theme::warning());
    }
    if is_running && sensor.last_read.is_some() {
        ("Live", theme::bright_green())
    } else {
        ("Ready", theme::deep_green())
    }
}

fn calibration_values(temperature: &str, moisture: &str, ec: &str) -> Result<[u16; 3], String> {
    let temperature = temperature
        .trim()
        .parse::<f32>()
        .map_err(|_| "Enter a valid temperature calibration value.".to_string())?;
    let moisture = moisture
        .trim()
        .parse::<f32>()
        .map_err(|_| "Enter a valid soil moisture calibration value.".to_string())?;
    let ec = ec
        .trim()
        .parse::<i32>()
        .map_err(|_| "Enter a whole-number conductivity calibration value.".to_string())?;
    if !temperature.is_finite() || !(-40.0..=80.0).contains(&temperature) {
        return Err("Temperature calibration must be between -40 and 80 °C.".into());
    }
    if !moisture.is_finite() || !(0.0..=100.0).contains(&moisture) {
        return Err("Soil moisture calibration must be between 0 and 100%.".into());
    }
    if !(0..=20_000).contains(&ec) {
        return Err("Conductivity calibration must be between 0 and 20000 µS/cm.".into());
    }
    let temp_raw = (temperature * 10.0).round() as i16 as u16;
    let moisture_raw = (moisture * 10.0).round() as i16 as u16;
    Ok([temp_raw, moisture_raw, ec as u16])
}

fn sensor_settings_values(
    temperature: &str,
    moisture: &str,
    ec: &str,
    coefficient_ec: &str,
    coefficient_salinity: &str,
    coefficient_tds: &str,
) -> Result<[u16; 6], String> {
    let calibration = calibration_values(temperature, moisture, ec)?;
    let coefficient_ec = coefficient_ec
        .trim()
        .parse::<f32>()
        .map_err(|_| "Enter a valid EC temperature coefficient.".to_string())?;
    let coefficient_salinity = coefficient_salinity
        .trim()
        .parse::<f32>()
        .map_err(|_| "Enter a valid salinity coefficient.".to_string())?;
    let coefficient_tds = coefficient_tds
        .trim()
        .parse::<f32>()
        .map_err(|_| "Enter a valid TDS coefficient.".to_string())?;
    if !coefficient_ec.is_finite() || !(0.0..=10.0).contains(&coefficient_ec) {
        return Err("EC temperature coefficient must be between 0.0% and 10.0%.".into());
    }
    if !coefficient_salinity.is_finite() || !(0.0..=1.0).contains(&coefficient_salinity) {
        return Err("Salinity coefficient must be between 0.00 and 1.00.".into());
    }
    if !coefficient_tds.is_finite() || !(0.0..=1.0).contains(&coefficient_tds) {
        return Err("TDS coefficient must be between 0.00 and 1.00.".into());
    }
    Ok([
        calibration[0],
        calibration[1],
        calibration[2],
        (coefficient_ec * 10.0).round() as u16,
        (coefficient_salinity * 100.0).round() as u16,
        (coefficient_tds * 100.0).round() as u16,
    ])
}
fn chart_value_name(value: ChartValue) -> &'static str {
    match value {
        ChartValue::Moisture => "Moisture (%)",
        ChartValue::Temperature => "Temperature (°C)",
        ChartValue::Ec => "Conductivity (µS/cm)",
    }
}
