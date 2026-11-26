use eframe::egui::{self, Color32, RichText};
use std::time::Duration;

use crate::{
    app::{App, ColorMode, RunMode},
    ui::theme::{self, brand_button},
    worker::Command,
};

impl App {
    pub(super) fn show_controls(&mut self, ui: &mut egui::Ui) {
        ui.heading("Sensors");
        ui.horizontal(|ui| {
            ui.label(format!("{} detected", self.sensors.len()));
            if ui
                .add_enabled(
                    self.run_mode.is_none() && !self.sensors.is_empty(),
                    egui::Button::new("All"),
                )
                .clicked()
            {
                for sensor in &mut self.sensors {
                    sensor.selected = true;
                }
            }
            if ui
                .add_enabled(
                    self.run_mode.is_none() && !self.sensors.is_empty(),
                    egui::Button::new("None"),
                )
                .clicked()
            {
                for sensor in &mut self.sensors {
                    sensor.selected = false;
                }
            }
        });
        ui.separator();
        if self.sensors.is_empty() {
            let message = if self.scanning {
                "Searching addresses 1–254…"
            } else if self.message.starts_with("No sensor detected") {
                "No sensor detected. Check sensor power and A/B wiring, then verify the COM port and baud rate."
            } else if self.message.starts_with("Scan cancelled") {
                "Scan cancelled. You can scan again or change the port settings."
            } else {
                "Scan the RS485 bus to find connected sensors."
            };
            ui.label(RichText::new(message).color(theme::muted_text()));
            ui.add_space(theme::spacing::SM);
            ui.small("Wiring: brown +DC, black GND, yellow RS485-A, blue RS485-B.");
        } else {
            let mut open_settings = None;
            egui::ScrollArea::vertical()
                .max_height(260.0)
                .show(ui, |ui| {
                    for sensor in &mut self.sensors {
                        ui.horizontal(|ui| {
                            ui.add_enabled_ui(self.run_mode.is_none(), |ui| {
                                ui.checkbox(&mut sensor.selected, "");
                            });
                            ui.label(RichText::new("●").color(sensor.color));
                            ui.vertical(|ui| {
                                ui.label(RichText::new(&sensor.name).strong());
                                let status = if let Some(last_read) = sensor.last_read {
                                    let age = last_read.elapsed();
                                    if sensor.status == "No response" {
                                        format!("No response · {}s", age.as_secs())
                                    } else if age
                                        > Duration::from_millis(
                                            self.poll_interval_ms.saturating_mul(3),
                                        )
                                    {
                                        format!("Stale · {}s", age.as_secs())
                                    } else {
                                        format!("Online · {}s", age.as_secs())
                                    }
                                } else {
                                    sensor.status.clone()
                                };
                                ui.small(format!("Address 0x{:02X} · {status}", sensor.address));
                            });
                            if self.color_mode == ColorMode::Sensor {
                                ui.color_edit_button_srgba(&mut sensor.color);
                            }
                            if ui
                                .button("⚙")
                                .on_hover_text("Sensor calibration settings")
                                .clicked()
                            {
                                open_settings = Some(sensor.address);
                            }
                        });
                    }
                });
            if let Some(address) = open_settings {
                self.settings_address = Some(address);
                self.calibration_temperature.clear();
                self.calibration_moisture.clear();
                self.calibration_ec.clear();
                self.coefficient_ec.clear();
                self.coefficient_salinity.clear();
                self.coefficient_tds.clear();
                self.calibration_busy = true;
                self.calibration_message = "Reading sensor settings…".into();
                let _ = self.tx.send(Command::ReadSensorSettings(address));
            }
        }

        ui.add_space(theme::spacing::SM);
        ui.heading("Measurements");
        ui.add_enabled_ui(self.run_mode.is_none(), |ui| {
            ui.checkbox(&mut self.fields.moisture, "Soil moisture (%)");
            ui.checkbox(&mut self.fields.temperature, "Temperature (°C)");
            ui.checkbox(&mut self.fields.ec, "Conductivity (µS/cm)");
            ui.checkbox(&mut self.fields.salinity, "Salinity (raw value)");
            ui.checkbox(&mut self.fields.tds, "TDS (raw value)");
        });
        ui.horizontal(|ui| {
            ui.radio_value(&mut self.color_mode, ColorMode::Sensor, "By sensor");
            ui.radio_value(&mut self.color_mode, ColorMode::Value, "By measurement");
        });
        if self.color_mode == ColorMode::Value {
            ui.horizontal_wrapped(|ui| {
                if self.fields.moisture {
                    ui.label("Moisture");
                    ui.color_edit_button_srgba(&mut self.moisture_color);
                }
                if self.fields.temperature {
                    ui.label("Temp");
                    ui.color_edit_button_srgba(&mut self.temperature_color);
                }
                if self.fields.ec {
                    ui.label("EC");
                    ui.color_edit_button_srgba(&mut self.ec_color);
                }
                if self.fields.salinity {
                    ui.label("Salinity");
                    ui.color_edit_button_srgba(&mut self.salinity_color);
                }
                if self.fields.tds {
                    ui.label("TDS");
                    ui.color_edit_button_srgba(&mut self.tds_color);
                }
            });
        }

        ui.add_space(theme::spacing::SM);
        ui.heading("Collection");
        ui.label(format!(
            "Polling interval: {}",
            format_interval(self.poll_interval_ms)
        ));
        ui.horizontal_wrapped(|ui| {
            for (label, interval) in [
                ("0.5 s", 500),
                ("1 s", 1_000),
                ("5 s", 5_000),
                ("30 s", 30_000),
                ("1 min", 60_000),
            ] {
                if ui
                    .selectable_label(self.poll_interval_ms == interval, label)
                    .clicked()
                {
                    self.poll_interval_ms = interval;
                    if self.run_mode.is_some() {
                        let _ = self
                            .tx
                            .send(Command::UpdateInterval(Duration::from_millis(interval)));
                    }
                }
            }
        });
        let interval_changed = ui
            .add(egui::Slider::new(&mut self.poll_interval_ms, 250..=60_000).suffix(" ms"))
            .changed();
        if interval_changed && self.run_mode.is_some() {
            let _ = self.tx.send(Command::UpdateInterval(Duration::from_millis(
                self.poll_interval_ms,
            )));
        }

        let selected_count = self.selected_addresses().len();
        let estimated_min_ms = if selected_count == 0 {
            0
        } else {
            let per_sensor_ms = (40_000_u64 / self.baud.max(1) as u64).saturating_add(50);
            per_sensor_ms.saturating_mul(selected_count as u64)
        };
        if self.run_mode.is_some()
            && estimated_min_ms > 0
            && self.poll_interval_ms < estimated_min_ms
        {
            ui.colored_label(theme::warning(), format!("Polling may be too fast for {selected_count} sensor(s)."))
                .on_hover_text(format!("Allow about {estimated_min_ms} ms per polling cycle at {} baud. The estimate includes Modbus traffic and turnaround time; actual sensor response time can vary.", self.baud));
        }

        match self.run_mode {
            None => {
                if ui
                    .add_enabled(!self.scanning, brand_button("▶  Live preview"))
                    .on_hover_text("View current readings without saving them. Shortcut: Space.")
                    .clicked()
                {
                    self.start(RunMode::Read);
                }
                if ui
                    .add_enabled(!self.scanning, egui::Button::new("●  Record to CSV"))
                    .on_hover_text("Append each sensor reading to a new CSV file.")
                    .clicked()
                {
                    self.start(RunMode::Acquire);
                }
            }
            Some(mode) => {
                ui.ctx().request_repaint_after(Duration::from_millis(100));
                let elapsed = self
                    .run_started
                    .map(|started| started.elapsed().as_secs())
                    .unwrap_or(0);
                let pulse =
                    ((elapsed as f32 * std::f32::consts::TAU).sin() * 0.5 + 0.5).clamp(0.0, 1.0);
                let dot_color = match mode {
                    RunMode::Read => theme::bright_green(),
                    RunMode::Acquire => theme::danger(),
                };
                ui.horizontal(|ui| {
                    ui.label(RichText::new("●").color(dot_color.gamma_multiply(0.5 + pulse * 0.5)));
                    let label = if mode == RunMode::Read {
                        "Reading"
                    } else {
                        "Recording"
                    };
                    ui.strong(format!("{label}… {:02}:{:02}", elapsed / 60, elapsed % 60));
                });
                if mode == RunMode::Acquire {
                    ui.label(format!("Readings captured: {}", self.readings_captured));
                    ui.label(
                        RichText::new(&self.csv_path)
                            .color(theme::muted_text())
                            .small(),
                    )
                    .on_hover_text(&self.csv_path);
                }
                if ui
                    .add(
                        egui::Button::new("■  Stop")
                            .fill(theme::danger())
                            .stroke(egui::Stroke::NONE)
                            .min_size(egui::vec2(ui.available_width(), 36.0)),
                    )
                    .clicked()
                {
                    let _ = self.tx.send(Command::Stop);
                }
            }
        }

        ui.add_space(theme::spacing::SM);
        egui::CollapsingHeader::new("Advanced sensor configuration")
            .default_open(false)
            .show(ui, |ui| {
                ui.label("Connect only one sensor. Device address is register 0x07D0; baud is 0x07D1. The register table marks both read/write, but the manual only describes read function 0x03; this app uses standard write function 0x06 and verifies with a readback.");
                ui.colored_label(Color32::DARK_RED, "Earlier app builds mistakenly wrote these settings to calibration registers 0x0050/0x0051. If you used an earlier build, verify the sensor calibration with the vendor tool before relying on measurements.");
                ui.horizontal(|ui| {
                    ui.label("Current");
                    ui.add(egui::TextEdit::singleline(&mut self.config_current_address).desired_width(48.0));
                    ui.label("New");
                    ui.add(egui::TextEdit::singleline(&mut self.config_new_address).desired_width(48.0));
                });
                ui.checkbox(&mut self.config_change_baud, "Also change sensor baud rate");
                ui.add_enabled_ui(self.config_change_baud, |ui| {
                    egui::ComboBox::from_id_salt("config_baud")
                        .selected_text(format!("{} baud", [2400, 4800, 9600][self.config_baud]))
                        .show_ui(ui, |ui| {
                            for (index, value) in [2400, 4800, 9600].iter().enumerate() {
                                ui.selectable_value(&mut self.config_baud, index, format!("{value} baud"));
                            }
                        });
                });
                if ui.add_enabled(self.run_mode.is_none() && !self.scanning, brand_button("Apply configuration")).clicked() {
                    match (self.config_current_address.parse::<u8>(), self.config_new_address.parse::<u8>()) {
                        (Ok(current), Ok(new)) if (1..=254).contains(&current) && (1..=254).contains(&new) => {
                            let baud = self.config_change_baud.then_some(self.config_baud as u8);
                            let _ = self.tx.send(Command::Configure(current, new, baud));
                        }
                        _ => self.message = "Addresses must be between 1 and 254.".into(),
                    }
                }
            });
        ui.add_space(theme::spacing::SM);
        ui.label(RichText::new(&self.message).color(theme::muted_text()));
    }
}

fn format_interval(milliseconds: u64) -> String {
    if milliseconds.is_multiple_of(60_000) {
        format!("{} min", milliseconds / 60_000)
    } else if milliseconds.is_multiple_of(1_000) {
        format!("{} s", milliseconds / 1_000)
    } else {
        format!("{milliseconds} ms")
    }
}
