mod chart;
mod sidebar;
pub(crate) mod theme;
mod workspace;

use eframe::egui::{self, Color32, RichText};
use std::{
    collections::VecDeque,
    fs,
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

use crate::{
    app::{App, Sample, Sensor},
    ui::theme::{brand_button, deep_green, palette},
    worker::{available_ports, Event},
};

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Message(message) => {
                    if message.starts_with("Could not open ") {
                        self.scan_port = None;
                    }
                    self.message = message;
                }
                Event::ScanStarted => {
                    self.scanning = true;
                    self.scan_progress = 0;
                    for threshold in &mut self.thresholds {
                        threshold.last_met_sensors.clear();
                    }
                }
                Event::ScanProgress(address) => self.scan_progress = address,
                Event::ScanFinished(addresses, cancelled_at) => {
                    self.scanning = false;
                    self.sensors = addresses
                        .iter()
                        .enumerate()
                        .map(|(i, address)| Sensor {
                            address: *address,
                            name: format!("Sensor {:02}", i + 1),
                            selected: true,
                            moisture: None,
                            temperature: None,
                            ec: None,
                            salinity: None,
                            tds: None,
                            color: palette(i),
                            status: "Ready".into(),
                            last_read: None,
                            history: VecDeque::new(),
                        })
                        .collect();
                    self.message = if let Some(address) = cancelled_at {
                        format!(
                            "Scan cancelled at address {address}; found {} sensor(s).",
                            self.sensors.len()
                        )
                    } else if self.sensors.is_empty() {
                        "No sensor detected. Check power, A/B wiring, COM port, and baud rate."
                            .into()
                    } else {
                        format!(
                            "Found {} sensor(s). Select sensors and values, then read or acquire data.",
                            self.sensors.len()
                        )
                    };
                }
                Event::Reading(address, moisture, temperature, ec, salinity, tds) => {
                    let reading_at = Instant::now();
                    if self.run_mode == Some(crate::app::RunMode::Acquire) {
                        self.readings_captured = self.readings_captured.saturating_add(1);
                    }
                    let previous = self
                        .sensors
                        .iter()
                        .find(|sensor| sensor.address == address)
                        .map(|sensor| (sensor.moisture, sensor.temperature, sensor.ec));
                    for threshold in &mut self.thresholds {
                        if !threshold.auto {
                            threshold.last_met_sensors.remove(&address);
                            continue;
                        }
                        let current_value = match threshold.measurement {
                            crate::app::ChartValue::Moisture => moisture,
                            crate::app::ChartValue::Temperature => temperature,
                            crate::app::ChartValue::Ec => ec as f32,
                        };
                        let previous_value = previous.and_then(|(moisture, temperature, ec)| {
                            match threshold.measurement {
                                crate::app::ChartValue::Moisture => moisture,
                                crate::app::ChartValue::Temperature => temperature,
                                crate::app::ChartValue::Ec => ec.map(f32::from),
                            }
                        });
                        let met = current_value >= threshold.value;
                        let was_met = threshold.last_met_sensors.contains(&address)
                            || previous_value.is_some_and(|value| value >= threshold.value);
                        if met && !was_met {
                            let sensor_name = self
                                .sensors
                                .iter()
                                .find(|sensor| sensor.address == address)
                                .map(|sensor| sensor.name.as_str())
                                .unwrap_or("Sensor");
                            let note = if threshold.auto_message.trim().is_empty() {
                                format!(
                                    "{} reached {} {}",
                                    sensor_name, threshold.label, current_value
                                )
                            } else {
                                format!("{}: {}", sensor_name, threshold.auto_message.trim())
                            };
                            self.annotations.push(crate::app::Annotation {
                                at: reading_at,
                                category: "Threshold".into(),
                                note,
                                color: threshold.color,
                            });
                        }
                        if met {
                            threshold.last_met_sensors.insert(address);
                        } else {
                            threshold.last_met_sensors.remove(&address);
                        }
                    }
                    if let Some(sensor) = self.sensors.iter_mut().find(|s| s.address == address) {
                        sensor.moisture = Some(moisture);
                        sensor.temperature = Some(temperature);
                        sensor.ec = Some(ec);
                        sensor.salinity = Some(salinity);
                        sensor.tds = Some(tds);
                        sensor.status = "Online".into();
                        sensor.last_read = Some(reading_at);
                        sensor.history.push_back(Sample {
                            at: reading_at,
                            moisture,
                            temperature,
                            ec,
                        });
                    }
                }
                Event::ReadError(address, error) => {
                    if let Some(sensor) = self.sensors.iter_mut().find(|s| s.address == address) {
                        sensor.status = "No response".into();
                    }
                    self.message = format!("Sensor {address} read failed: {error}");
                }
                Event::RunState(mode) => {
                    self.run_mode = mode;
                    self.run_started = mode.map(|_| Instant::now());
                    if mode.is_some() && self.experiment_started.is_none() {
                        self.experiment_started = self.run_started;
                    }
                    if mode == Some(crate::app::RunMode::Acquire) {
                        self.readings_captured = 0;
                    }
                }
                Event::SensorSettingsRead(address, result)
                    if self.settings_address == Some(address) =>
                {
                    self.calibration_busy = false;
                    match result {
                        Ok(
                            [temperature, moisture, ec, coefficient_ec, coefficient_salinity, coefficient_tds],
                        ) => {
                            self.calibration_temperature =
                                format!("{:.1}", temperature as i16 as f32 / 10.0);
                            self.calibration_moisture =
                                format!("{:.1}", moisture as i16 as f32 / 10.0);
                            self.calibration_ec = (ec as i16).to_string();
                            self.coefficient_ec = format!("{:.1}", coefficient_ec as f32 / 10.0);
                            self.coefficient_salinity =
                                format!("{:.2}", coefficient_salinity as f32 / 100.0);
                            self.coefficient_tds = format!("{:.2}", coefficient_tds as f32 / 100.0);
                            self.calibration_message =
                                "Calibration values loaded from sensor.".into();
                        }
                        Err(error) => {
                            self.calibration_message =
                                format!("Could not read calibration values: {error}")
                        }
                    }
                }
                Event::SensorSettingsSaved(address, result)
                    if self.settings_address == Some(address) =>
                {
                    self.calibration_busy = false;
                    match result {
                        Ok(
                            [temperature, moisture, ec, coefficient_ec, coefficient_salinity, coefficient_tds],
                        ) => {
                            self.calibration_temperature =
                                format!("{:.1}", temperature as i16 as f32 / 10.0);
                            self.calibration_moisture =
                                format!("{:.1}", moisture as i16 as f32 / 10.0);
                            self.calibration_ec = (ec as i16).to_string();
                            self.coefficient_ec = format!("{:.1}", coefficient_ec as f32 / 10.0);
                            self.coefficient_salinity =
                                format!("{:.2}", coefficient_salinity as f32 / 100.0);
                            self.coefficient_tds = format!("{:.2}", coefficient_tds as f32 / 100.0);
                            self.calibration_message =
                                "Calibration values saved and verified.".into();
                        }
                        Err(error) => {
                            self.calibration_message = format!("Calibration save failed: {error}")
                        }
                    }
                }
                Event::SensorSettingsRead(_, _) | Event::SensorSettingsSaved(_, _) => {}
            }
        }

        if self.logo.is_none() {
            let image =
                image::load_from_memory(include_bytes!("../../assets/atis-logo-compact.png"))
                    .expect("ATIS compact logo should be a valid PNG")
                    .to_rgba8();
            let size = [image.width() as usize, image.height() as usize];
            self.logo = Some(ctx.load_texture(
                "atis-brand-logo",
                egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw()),
                egui::TextureOptions::LINEAR,
            ));
            let font_candidates = [
                std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default())
                    .join("Microsoft/Windows/Fonts/Inter-Regular.ttf"),
                std::path::PathBuf::from(r"C:\Windows\Fonts\Inter.ttf"),
                std::path::PathBuf::from(r"C:\Windows\Fonts\arial.ttf"),
            ];
            if let Some(font_bytes) = font_candidates.iter().find_map(|path| fs::read(path).ok()) {
                let mut fonts = egui::FontDefinitions::default();
                let font_name = "atis_ui_font".to_string();
                fonts
                    .font_data
                    .insert(font_name.clone(), egui::FontData::from_owned(font_bytes));
                if let Some(proportional) = fonts.families.get_mut(&egui::FontFamily::Proportional)
                {
                    proportional.insert(0, font_name);
                }
                ctx.set_fonts(fonts);
            }
        }

        if ctx.input(|input| input.key_pressed(egui::Key::Space)) && !ctx.wants_keyboard_input() {
            match self.run_mode {
                None => self.start(crate::app::RunMode::Read),
                Some(crate::app::RunMode::Read) => {
                    let _ = self.tx.send(crate::worker::Command::Stop);
                }
                Some(crate::app::RunMode::Acquire) => {}
            }
        }
        theme::apply(ctx);

        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            egui::Frame::none()
                .fill(Color32::WHITE)
                .stroke(egui::Stroke::new(1.0_f32, theme::border()))
                .inner_margin(egui::Margin::symmetric(
                    theme::spacing::LG,
                    theme::spacing::SM,
                ))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if let Some(logo) = &self.logo {
                            ui.add(egui::Image::new((logo.id(), egui::vec2(132.0, 68.5))));
                        }
                        ui.separator();
                        ui.vertical(|ui| {
                            ui.heading(RichText::new("Soil Sensor Monitor").color(Color32::BLACK));
                            ui.label(
                                RichText::new("MULTI-SENSOR RS485 · MODBUS RTU")
                                    .color(deep_green())
                                    .small(),
                            );
                        });
                        if let Some(connection) = &self.scan_port {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let state = if self.scanning {
                                        "◉ Scanning"
                                    } else {
                                        "● Bus"
                                    };
                                    ui.label(
                                        RichText::new(format!("{state} · {connection}"))
                                            .color(deep_green())
                                            .strong(),
                                    );
                                },
                            );
                        } else {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new("● Disconnected").color(theme::muted_text()),
                                    );
                                },
                            );
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Port");
                        egui::ComboBox::from_id_salt("port")
                            .selected_text(
                                self.ports
                                    .get(self.selected_port)
                                    .cloned()
                                    .unwrap_or_else(|| "No COM port".into()),
                            )
                            .show_ui(ui, |ui| {
                                for (index, port) in self.ports.iter().enumerate() {
                                    ui.selectable_value(&mut self.selected_port, index, port);
                                }
                            });
                        if ui.button("↻").on_hover_text("Refresh COM ports").clicked() {
                            self.ports = available_ports();
                            self.selected_port =
                                self.selected_port.min(self.ports.len().saturating_sub(1));
                        }
                        ui.label("Baud");
                        egui::ComboBox::from_id_salt("scan_baud")
                            .selected_text(self.baud.to_string())
                            .show_ui(ui, |ui| {
                                for baud in [2400, 4800, 9600] {
                                    ui.selectable_value(&mut self.baud, baud, baud.to_string());
                                }
                            });
                        if self.scanning {
                            if ui.button("Cancel scan").clicked() {
                                self.scan_cancel.store(true, Ordering::Release);
                                self.message = "Cancelling scan…".into();
                            }
                        } else if ui
                            .add_enabled(self.run_mode.is_none(), brand_button("Scan sensors"))
                            .clicked()
                        {
                            self.scan();
                        }
                    });
                    if self.scanning {
                        ui.add(
                            egui::ProgressBar::new(self.scan_progress as f32 / 254.0)
                                .fill(deep_green())
                                .text(
                                    RichText::new(format!(
                                        "Scanning addresses 1–254 · {} / 254 · typically 20–25 seconds",
                                        self.scan_progress
                                    ))
                                    .color(Color32::WHITE)
                                    .strong(),
                                )
                                .desired_width(ui.available_width()),
                        );
                    }
                });
        });

        egui::SidePanel::left("experiment_controls")
            .resizable(true)
            .default_width(285.0)
            .min_width(240.0)
            .show(ctx, |ui| self.show_controls(ui));

        egui::CentralPanel::default().show(ctx, |ui| self.show_workspace(ui));
        self.show_sensor_settings(ctx);
        ctx.request_repaint_after(Duration::from_millis(100));
    }
}
