use chrono::Local;
use eframe::egui::{self, Color32, RichText, TextureHandle};
use rfd::FileDialog;
use serialport::{DataBits, Parity, SerialPort, StopBits};
use std::{
    collections::VecDeque,
    fs::{self, OpenOptions},
    io::Write,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

struct Sensor {
    address: u8,
    name: String,
    selected: bool,
    moisture: Option<f32>,
    temperature: Option<f32>,
    ec: Option<u16>,
    salinity: Option<u16>,
    tds: Option<u16>,
    color: Color32,
    status: String,
    last_read: Option<Instant>,
    history: VecDeque<Sample>,
}

struct Sample {
    at: Instant,
    moisture: f32,
    temperature: f32,
    ec: u16,
}

#[derive(Clone, Copy)]
struct Fields {
    moisture: bool,
    temperature: bool,
    ec: bool,
    salinity: bool,
    tds: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum ColorMode {
    Sensor,
    Value,
}

#[derive(Clone, Copy, PartialEq)]
enum RunMode {
    Read,
    Acquire,
}

#[derive(Clone, Copy, PartialEq)]
enum ChartValue {
    Moisture,
    Temperature,
    Ec,
}

struct RunRequest {
    mode: RunMode,
    sensors: Vec<u8>,
    fields: Fields,
    interval: Duration,
    path: String,
}

enum Command {
    Scan(String, u32),
    Run(RunRequest),
    UpdateInterval(Duration),
    Stop,
    Configure(u8, u8, Option<u8>),
    ReadSensorSettings(u8),
    SaveSensorSettings(u8, [u16; 6]),
}

enum Event {
    Message(String),
    ScanStarted,
    ScanProgress(u8),
    ScanFinished(Vec<u8>, Option<u8>),
    Reading(u8, f32, f32, u16, u16, u16),
    ReadError(u8, String),
    RunState(Option<RunMode>),
    SensorSettingsRead(u8, Result<[u16; 6], String>),
    SensorSettingsSaved(u8, Result<[u16; 6], String>),
}

fn main() -> eframe::Result<()> {
    let app_icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/atis-app-icon.png"))
        .expect("ATIS app icon should be a valid PNG");
    let (tx, rx) = mpsc::channel();
    let (events_tx, events_rx) = mpsc::channel();
    let scan_cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&scan_cancel);
    thread::spawn(move || worker(rx, events_tx, worker_cancel));
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1080.0, 760.0])
            .with_min_inner_size([800.0, 600.0])
            .with_icon(app_icon),
        ..Default::default()
    };
    eframe::run_native(
        "ATIS Soil Sensor Monitor",
        options,
        Box::new(move |_cc| Ok(Box::new(App::new(tx, events_rx, scan_cancel)))),
    )
}

struct App {
    tx: Sender<Command>,
    events: Receiver<Event>,
    scan_cancel: Arc<AtomicBool>,
    ports: Vec<String>,
    selected_port: usize,
    baud: u32,
    sensors: Vec<Sensor>,
    scanning: bool,
    scan_progress: u8,
    fields: Fields,
    color_mode: ColorMode,
    moisture_color: Color32,
    temperature_color: Color32,
    ec_color: Color32,
    salinity_color: Color32,
    tds_color: Color32,
    poll_interval_ms: u64,
    csv_path: String,
    scan_port: Option<String>,
    chart_value: ChartValue,
    run_mode: Option<RunMode>,
    message: String,
    config_current_address: String,
    config_new_address: String,
    config_baud: usize,
    config_change_baud: bool,
    settings_address: Option<u8>,
    calibration_temperature: String,
    calibration_moisture: String,
    calibration_ec: String,
    coefficient_ec: String,
    coefficient_salinity: String,
    coefficient_tds: String,
    calibration_busy: bool,
    calibration_message: String,
    logo: Option<TextureHandle>,
}

impl App {
    fn new(tx: Sender<Command>, events: Receiver<Event>, scan_cancel: Arc<AtomicBool>) -> Self {
        let ports = available_ports();
        Self {
            tx,
            events,
            scan_cancel,
            ports,
            selected_port: 0,
            baud: 4800,
            sensors: Vec::new(),
            scanning: false,
            scan_progress: 0,
            fields: Fields {
                moisture: true,
                temperature: true,
                ec: true,
                salinity: false,
                tds: false,
            },
            color_mode: ColorMode::Sensor,
            moisture_color: Color32::from_rgb(20, 115, 75),
            temperature_color: Color32::from_rgb(185, 95, 25),
            ec_color: Color32::from_rgb(25, 100, 175),
            salinity_color: Color32::from_rgb(135, 70, 165),
            tds_color: Color32::from_rgb(185, 55, 75),
            poll_interval_ms: 1000,
            csv_path: "soil_readings.csv".into(),
            scan_port: None,
            chart_value: ChartValue::Moisture,
            run_mode: None,
            message: "Choose the adapter and baud rate, then scan for sensors.".into(),
            config_current_address: "1".into(),
            config_new_address: "2".into(),
            config_baud: 1,
            config_change_baud: false,
            settings_address: None,
            calibration_temperature: String::new(),
            calibration_moisture: String::new(),
            calibration_ec: String::new(),
            coefficient_ec: String::new(),
            coefficient_salinity: String::new(),
            coefficient_tds: String::new(),
            calibration_busy: false,
            calibration_message: "Reading calibration values…".into(),
            logo: None,
        }
    }

    fn scan(&mut self) {
        let Some(port) = self.ports.get(self.selected_port).cloned() else {
            self.message =
                "No COM port is available. Connect the USB-to-RS485 adapter and refresh ports."
                    .into();
            return;
        };
        self.scanning = true;
        self.scan_cancel.store(false, Ordering::Release);
        self.scan_progress = 0;
        self.scan_port = Some(format!("{port} · {} baud", self.baud));
        self.sensors.clear();
        self.message = format!("Scanning {port} at {} baud…", self.baud);
        let _ = self.tx.send(Command::Scan(port, self.baud));
    }

    fn selected_addresses(&self) -> Vec<u8> {
        self.sensors
            .iter()
            .filter(|sensor| sensor.selected)
            .map(|sensor| sensor.address)
            .collect()
    }

    fn selected_fields(&self) -> usize {
        [
            self.fields.moisture,
            self.fields.temperature,
            self.fields.ec,
            self.fields.salinity,
            self.fields.tds,
        ]
        .into_iter()
        .filter(|selected| *selected)
        .count()
    }

    fn start(&mut self, mode: RunMode) {
        if self.scanning {
            self.message = "Wait for the sensor scan to finish first.".into();
            return;
        }
        let sensors = self.selected_addresses();
        if sensors.is_empty() {
            self.message = "Select at least one detected sensor.".into();
            return;
        }
        if self.selected_fields() == 0 {
            self.message = "Select at least one value to read.".into();
            return;
        }
        let chart_available = self.fields.moisture || self.fields.temperature || self.fields.ec;
        if chart_available
            && !matches!(
                (self.chart_value, self.fields),
                (ChartValue::Moisture, Fields { moisture: true, .. })
                    | (
                        ChartValue::Temperature,
                        Fields {
                            temperature: true,
                            ..
                        }
                    )
                    | (ChartValue::Ec, Fields { ec: true, .. })
            )
        {
            self.chart_value = if self.fields.moisture {
                ChartValue::Moisture
            } else if self.fields.temperature {
                ChartValue::Temperature
            } else if self.fields.ec {
                ChartValue::Ec
            } else {
                self.chart_value
            };
        }
        let path = if mode == RunMode::Acquire {
            let default_name =
                format!("soil_readings_{}.csv", Local::now().format("%Y%m%d_%H%M%S"));
            let Some(path) = FileDialog::new()
                .add_filter("CSV file", &["csv"])
                .set_file_name(&default_name)
                .save_file()
            else {
                self.message = "Acquisition cancelled. No file was created.".into();
                return;
            };
            if path.exists() {
                self.message = "That CSV file already exists. Choose a new filename to keep each acquisition's columns consistent.".into();
                return;
            }
            path.display().to_string()
        } else {
            String::new()
        };
        if mode == RunMode::Acquire {
            self.csv_path = path.clone();
        }
        let request = RunRequest {
            mode,
            sensors,
            fields: self.fields,
            interval: Duration::from_millis(self.poll_interval_ms),
            path,
        };
        let _ = self.tx.send(Command::Run(request));
    }

    fn show_controls(&mut self, ui: &mut egui::Ui) {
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
            ui.label(RichText::new(message).color(Color32::GRAY));
            ui.add_space(6.0);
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

        ui.add_space(8.0);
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

        ui.add_space(8.0);
        ui.heading("Collection");
        ui.label(format!("Polling interval: {} ms", self.poll_interval_ms));
        let interval_changed = ui
            .add(egui::Slider::new(&mut self.poll_interval_ms, 250..=10_000).suffix(" ms"))
            .changed();
        if interval_changed && self.run_mode.is_some() {
            let _ = self.tx.send(Command::UpdateInterval(Duration::from_millis(
                self.poll_interval_ms,
            )));
        }
        match self.run_mode {
            None => {
                if ui
                    .add_enabled(!self.scanning, brand_button("▶  Read sensors"))
                    .clicked()
                {
                    self.start(RunMode::Read);
                }
                if ui
                    .add_enabled(!self.scanning, brand_button("●  Acquire data"))
                    .clicked()
                {
                    self.start(RunMode::Acquire);
                }
            }
            Some(RunMode::Read) => {
                ui.label(
                    RichText::new("● LIVE READING")
                        .color(Color32::from_rgb(20, 135, 75))
                        .strong(),
                );
                if ui.button("Stop reading").clicked() {
                    let _ = self.tx.send(Command::Stop);
                }
            }
            Some(RunMode::Acquire) => {
                ui.label(
                    RichText::new("● RECORDING CSV")
                        .color(Color32::from_rgb(190, 55, 55))
                        .strong(),
                );
                if ui.button("Stop and save").clicked() {
                    let _ = self.tx.send(Command::Stop);
                }
                ui.small(self.csv_path.clone());
            }
        }

        ui.add_space(8.0);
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
        ui.add_space(6.0);
        ui.label(RichText::new(&self.message).color(Color32::DARK_GRAY));
    }

    fn show_workspace(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("Experiment");
            ui.separator();
            let state = match self.run_mode {
                Some(RunMode::Read) => "Live data",
                Some(RunMode::Acquire) => "Recording",
                None => "Ready",
            };
            ui.label(RichText::new(state).color(brand_deep_green()).strong());
            if let Some(bus) = &self.scan_port {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(bus);
                });
            }
        });
        ui.separator();

        if self.sensors.is_empty() {
            ui.vertical_centered(|ui| {
                ui.add_space(100.0);
                ui.heading(if self.scanning { "Scanning the sensor bus" } else if self.message.starts_with("No sensor detected") { "No sensors detected" } else { "Ready to connect" });
                ui.add_space(8.0);
                ui.label("Choose a serial port and baud rate above, then scan for soil sensors.");
                ui.label("When sensors appear, select measurements and start a live read or CSV acquisition.");
                if self.scanning {
                    ui.add_space(12.0);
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
                egui::ScrollArea::horizontal().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for sensor in self.sensors.iter().filter(|sensor| sensor.selected) {
                            let mut metrics = Vec::new();
                            if self.fields.moisture {
                                metrics.push((
                                    "Moisture (%)",
                                    sensor.moisture.map(|v| format!("{v:.1}")).unwrap_or_else(|| "—".into()),
                                    if self.color_mode == ColorMode::Sensor { sensor.color } else { self.moisture_color },
                                ));
                            }
                            if self.fields.temperature {
                                metrics.push((
                                    "Temp (°C)",
                                    sensor.temperature.map(|v| format!("{v:.1}")).unwrap_or_else(|| "—".into()),
                                    if self.color_mode == ColorMode::Sensor { sensor.color } else { self.temperature_color },
                                ));
                            }
                            if self.fields.ec {
                                metrics.push((
                                    "EC (µS/cm)",
                                    sensor.ec.map(|v| v.to_string()).unwrap_or_else(|| "—".into()),
                                    if self.color_mode == ColorMode::Sensor { sensor.color } else { self.ec_color },
                                ));
                            }
                            if self.fields.salinity {
                                metrics.push((
                                    "Salinity",
                                    sensor.salinity.map(|v| v.to_string()).unwrap_or_else(|| "—".into()),
                                    if self.color_mode == ColorMode::Sensor { sensor.color } else { self.salinity_color },
                                ));
                            }
                            if self.fields.tds {
                                metrics.push((
                                    "TDS",
                                    sensor.tds.map(|v| v.to_string()).unwrap_or_else(|| "—".into()),
                                    if self.color_mode == ColorMode::Sensor { sensor.color } else { self.tds_color },
                                ));
                            }
                            let content_width = match metrics.len() {
                                0 | 1 => 134.0,
                                2 => 164.0,
                                _ => 212.0,
                            };
                            egui::Frame::group(ui.style()).show(ui, |ui| {
                                ui.set_width(content_width);
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("●").color(sensor.color));
                                    ui.label(RichText::new(&sensor.name).strong());
                                    ui.small(format!("0x{:02X}", sensor.address));
                                });
                                ui.separator();
                                ui.spacing_mut().item_spacing.x = 4.0;
                                ui.horizontal_wrapped(|ui| {
                                    for (title, value, color) in &metrics {
                                        ui.allocate_ui_with_layout(
                                            egui::vec2(68.0, 42.0),
                                            egui::Layout::top_down(egui::Align::Min),
                                            |ui| reading_digit(ui, title, value, *color),
                                        );
                                    }
                                });
                            });
                        }
                    });
                });
            }

            ui.small("Measurement note: the manual recommends soil moisture above about 20% for representative soil conductivity readings. Shade the sensor from direct sunlight to reduce heating that can affect temperature readings.");

            ui.add_space(10.0);
            if self.fields.moisture || self.fields.temperature || self.fields.ec {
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
                    ui.label("Last 2 minutes");
                });
                draw_trend(ui, &self.sensors, self.chart_value);
            } else {
                ui.label("Trend charts are available for moisture, temperature, and conductivity.");
            }

            ui.add_space(10.0);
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
    }
}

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
                    if let Some(sensor) = self.sensors.iter_mut().find(|s| s.address == address) {
                        sensor.moisture = Some(moisture);
                        sensor.temperature = Some(temperature);
                        sensor.ec = Some(ec);
                        sensor.salinity = Some(salinity);
                        sensor.tds = Some(tds);
                        sensor.status = "Online".into();
                        sensor.last_read = Some(Instant::now());
                        sensor.history.push_back(Sample {
                            at: Instant::now(),
                            moisture,
                            temperature,
                            ec,
                        });
                        while sensor.history.len() > 120 {
                            sensor.history.pop_front();
                        }
                    }
                }
                Event::ReadError(address, error) => {
                    if let Some(sensor) = self.sensors.iter_mut().find(|s| s.address == address) {
                        sensor.status = "No response".into();
                    }
                    self.message = format!("Sensor {address} read failed: {error}");
                }
                Event::RunState(mode) => self.run_mode = mode,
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
            let image = image::load_from_memory(include_bytes!("../assets/atis-logo-compact.png"))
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

        ctx.set_visuals(egui::Visuals::light());
        ctx.style_mut(|style| {
            style.visuals.panel_fill = Color32::WHITE;
            style.visuals.window_fill = Color32::WHITE;
            style.visuals.selection.bg_fill = brand_deep_green();
            style.visuals.widgets.active.bg_fill = brand_deep_green();
            style.visuals.widgets.hovered.bg_fill = Color32::from_rgb(235, 241, 226);
            style.visuals.widgets.inactive.bg_fill = Color32::from_rgb(247, 248, 244);
            style.visuals.hyperlink_color = brand_deep_green();
            style.spacing.item_spacing = egui::vec2(8.0, 7.0);
        });

        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            egui::Frame::none()
                .fill(Color32::WHITE)
                .stroke(egui::Stroke::new(1.0_f32, Color32::from_rgb(225, 231, 218)))
                .inner_margin(egui::Margin::symmetric(14.0, 8.0))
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
                                    .color(brand_deep_green())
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
                                            .color(brand_deep_green())
                                            .strong(),
                                    );
                                },
                            );
                        } else {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(RichText::new("● Disconnected").color(Color32::GRAY));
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
                                .fill(brand_deep_green())
                                .text(format!(
                                    "Scanning addresses 1–254 · {} / 254 · typically 20–25 seconds",
                                    self.scan_progress
                                ))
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
        if let Some(address) = self.settings_address {
            let mut open = true;
            egui::Window::new(format!("Sensor settings · 0x{address:02X}"))
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .default_width(360.0)
                .show(ctx, |ui| {
                    ui.label("Calibration values and derived-value coefficients");
                    ui.add_space(8.0);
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
                    ui.add_space(8.0);
                    ui.small("Calibration: temperature/moisture use tenths; conductivity is an integer. Coefficient defaults: EC 0.0%, salinity 0.55, TDS 0.50.");
                    ui.label(RichText::new(&self.calibration_message).color(Color32::DARK_GRAY));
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
        ctx.request_repaint_after(Duration::from_millis(100));
    }
}

fn available_ports() -> Vec<String> {
    serialport::available_ports()
        .map(|ports| ports.into_iter().map(|port| port.port_name).collect())
        .unwrap_or_default()
}

fn brand_deep_green() -> Color32 {
    Color32::from_rgb(56, 99, 46)
}

fn brand_button(label: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(label).color(Color32::WHITE).strong())
        .fill(brand_deep_green())
        .stroke(egui::Stroke::NONE)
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

fn palette(index: usize) -> Color32 {
    [
        Color32::from_rgb(91, 160, 74),
        Color32::from_rgb(157, 181, 53),
        Color32::from_rgb(52, 122, 87),
        Color32::from_rgb(139, 94, 52),
        Color32::from_rgb(56, 99, 46),
        Color32::from_rgb(107, 127, 49),
        Color32::from_rgb(73, 139, 103),
        Color32::from_rgb(177, 135, 89),
    ][index % 8]
}

fn chart_value_name(value: ChartValue) -> &'static str {
    match value {
        ChartValue::Moisture => "Moisture (%)",
        ChartValue::Temperature => "Temperature (°C)",
        ChartValue::Ec => "Conductivity (µS/cm)",
    }
}

fn reading_digit(ui: &mut egui::Ui, title: &str, value: &str, color: Color32) {
    ui.spacing_mut().item_spacing.y = 2.0;
    ui.vertical(|ui| {
        ui.label(RichText::new(title).color(Color32::DARK_GRAY).small());
        ui.label(RichText::new(value).size(20.0).strong().color(color));
    });
}

fn draw_trend(ui: &mut egui::Ui, sensors: &[Sensor], value: ChartValue) {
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
    painter.rect_filled(rect, 4.0, Color32::from_rgb(247, 248, 244));
    if series.is_empty() {
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "Waiting for enough readings to draw a trend…",
            egui::FontId::proportional(14.0),
            Color32::DARK_GRAY,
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
            egui::Stroke::new(1.0_f32, Color32::from_gray(218)),
        );
    }
    painter.text(
        egui::pos2(rect.left() + 5.0, plot.top()),
        egui::Align2::LEFT_TOP,
        format!("{max_y:.1}"),
        egui::FontId::proportional(11.0),
        Color32::DARK_GRAY,
    );
    painter.text(
        egui::pos2(rect.left() + 5.0, plot.bottom()),
        egui::Align2::LEFT_BOTTOM,
        format!("{min_y:.1}"),
        egui::FontId::proportional(11.0),
        Color32::DARK_GRAY,
    );
    painter.text(
        egui::pos2(plot.left(), plot.bottom() + 4.0),
        egui::Align2::LEFT_TOP,
        "2 min ago",
        egui::FontId::proportional(11.0),
        Color32::DARK_GRAY,
    );
    painter.text(
        egui::pos2(plot.center().x, plot.bottom() + 4.0),
        egui::Align2::CENTER_TOP,
        "1 min ago",
        egui::FontId::proportional(11.0),
        Color32::DARK_GRAY,
    );
    painter.text(
        egui::pos2(plot.right(), plot.bottom() + 4.0),
        egui::Align2::RIGHT_TOP,
        "Now",
        egui::FontId::proportional(11.0),
        Color32::DARK_GRAY,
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

fn worker(rx: Receiver<Command>, tx: Sender<Event>, scan_cancel: Arc<AtomicBool>) {
    let mut port: Option<Box<dyn SerialPort>> = None;
    let mut current_run: Option<RunRequest> = None;
    let mut next_poll = Instant::now();
    loop {
        while let Ok(command) = rx.try_recv() {
            match command {
                Command::Scan(name, baud) => {
                    current_run = None;
                    // Release the previous COM handle before opening it for a rescan.
                    // Windows keeps serial ports exclusive while the old handle is alive.
                    drop(port.take());
                    let _ = tx.send(Event::RunState(None));
                    let _ = tx.send(Event::ScanStarted);
                    match serialport::new(name.clone(), baud)
                        .data_bits(DataBits::Eight)
                        .parity(Parity::None)
                        .stop_bits(StopBits::One)
                        .timeout(Duration::from_millis(90))
                        .open()
                    {
                        Ok(mut opened) => {
                            let _ = tx.send(Event::Message(format!(
                                "Scanning {name} at {baud} baud. This may take several seconds."
                            )));
                            let mut found = Vec::new();
                            let mut cancelled_at = None;
                            for address in 1..=254u8 {
                                if scan_cancel.load(Ordering::Acquire) {
                                    cancelled_at = Some(address.saturating_sub(1));
                                    break;
                                }
                                if read_registers(opened.as_mut(), address, 0, 3).is_ok() {
                                    found.push(address);
                                }
                                let _ = tx.send(Event::ScanProgress(address));
                            }
                            let _ = opened.set_timeout(Duration::from_millis(250));
                            port = Some(opened);
                            let _ = tx.send(Event::ScanFinished(found, cancelled_at));
                        }
                        Err(error) => {
                            port = None;
                            let _ = tx.send(Event::ScanFinished(Vec::new(), None));
                            let _ =
                                tx.send(Event::Message(format!("Could not open {name}: {error}")));
                        }
                    }
                }
                Command::Run(request) => {
                    if port.is_some() {
                        let mode = request.mode;
                        if mode == RunMode::Acquire {
                            if let Err(error) = create_csv(&request.path, request.fields) {
                                let _ = tx
                                    .send(Event::Message(format!("Could not create CSV: {error}")));
                                continue;
                            }
                        }
                        current_run = Some(request);
                        next_poll = Instant::now();
                        let _ = tx.send(Event::RunState(Some(mode)));
                        let _ = tx.send(Event::Message(match mode {
                            RunMode::Read => "Live reading started.".into(),
                            RunMode::Acquire => {
                                "Acquisition started; CSV rows are written as readings arrive."
                                    .into()
                            }
                        }));
                    } else {
                        let _ = tx.send(Event::Message(
                            "Scan a sensor bus before starting a read.".into(),
                        ));
                    }
                }
                Command::UpdateInterval(interval) => {
                    if let Some(run) = current_run.as_mut() {
                        run.interval = interval;
                        next_poll = Instant::now() + interval;
                        let _ = tx.send(Event::Message(format!(
                            "Polling rate updated to {} ms.",
                            interval.as_millis()
                        )));
                    }
                }
                Command::Stop => {
                    let stopped = current_run.take();
                    let _ = tx.send(Event::RunState(None));
                    let message = match stopped {
                        Some(run) if run.mode == RunMode::Acquire => {
                            format!("Acquisition stopped. CSV saved to {}.", run.path)
                        }
                        _ => "Live reading stopped.".into(),
                    };
                    let _ = tx.send(Event::Message(message));
                }
                Command::Configure(current, new_address, baud_code) => {
                    if let Some(serial) = port.as_mut() {
                        let _ = serial.set_timeout(Duration::from_millis(750));
                        let mut result =
                            write_register(serial.as_mut(), current, 0x07d0, new_address as u16)
                                .map_err(|error| format!("address write failed: {error}"));
                        if result.is_ok() {
                            if let Some(code) = baud_code {
                                result = write_register(
                                    serial.as_mut(),
                                    new_address,
                                    0x07d1,
                                    code as u16,
                                )
                                .map_err(|error| {
                                    format!("address was changed, but baud write failed: {error}")
                                });
                                if result.is_ok() {
                                    let rate = match code {
                                        0 => 2400,
                                        1 => 4800,
                                        _ => 9600,
                                    };
                                    result = serial.set_baud_rate(rate)
                                        .map_err(|error| format!("sensor baud may be {rate}, but adapter baud update failed: {error}"));
                                }
                            }
                        }
                        if result.is_ok() {
                            match read_registers(
                                serial.as_mut(),
                                new_address,
                                0x07d0,
                                if baud_code.is_some() { 2 } else { 1 },
                            ) {
                                Ok(values)
                                    if values.first() == Some(&(new_address as u16))
                                        && baud_code.map_or(true, |code| {
                                            values.get(1) == Some(&(code as u16))
                                        }) =>
                                {
                                    let rate_note = baud_code
                                        .map(|code| {
                                            format!(
                                                " Baud verified at {}.",
                                                match code {
                                                    0 => 2400,
                                                    1 => 4800,
                                                    _ => 9600,
                                                }
                                            )
                                        })
                                        .unwrap_or_default();
                                    let _ = tx.send(Event::Message(format!("Address {new_address} verified.{rate_note} Scan again to refresh the sensor list.")));
                                }
                                Ok(_) => {
                                    let _ = tx.send(Event::Message("The sensor replied, but its address/baud values did not match. Scan again at the new settings.".into()));
                                }
                                Err(error) => {
                                    let _ = tx.send(Event::Message(format!("The address write was acknowledged, but verification failed: {error}. Scan again at address {new_address} and the current sensor baud.")));
                                }
                            }
                        } else if let Err(error) = result {
                            let _ = tx.send(Event::Message(format!("Configuration failed: {error}. Use one sensor on the bus; if this repeats, the device may not support Modbus function 0x06.")));
                        }
                        let _ = serial.set_timeout(Duration::from_millis(250));
                    }
                }
                Command::ReadSensorSettings(address) => {
                    let result = match port.as_mut() {
                        Some(serial) => read_sensor_settings(serial.as_mut(), address),
                        None => Err("scan a sensor bus before opening its settings".into()),
                    };
                    let _ = tx.send(Event::SensorSettingsRead(address, result));
                }
                Command::SaveSensorSettings(address, values) => {
                    let result = match port.as_mut() {
                        Some(serial) => {
                            let _ = serial.set_timeout(Duration::from_millis(750));
                            let result = save_sensor_settings(serial.as_mut(), address, values);
                            let _ = serial.set_timeout(Duration::from_millis(250));
                            result
                        }
                        None => Err("sensor bus is not connected".into()),
                    };
                    let _ = tx.send(Event::SensorSettingsSaved(address, result));
                }
            }
        }

        if let Some(run) = &current_run {
            if Instant::now() >= next_poll {
                if let Some(serial) = port.as_mut() {
                    for address in &run.sensors {
                        match read_registers(serial.as_mut(), *address, 0, 5) {
                            Ok(registers) if registers.len() == 5 => {
                                let moisture = registers[0] as f32 / 10.0;
                                let temperature = (registers[1] as i16) as f32 / 10.0;
                                let ec = registers[2];
                                let salinity = registers[3];
                                let tds = registers[4];
                                let _ = tx.send(Event::Reading(
                                    *address,
                                    moisture,
                                    temperature,
                                    ec,
                                    salinity,
                                    tds,
                                ));
                                if run.mode == RunMode::Acquire {
                                    if let Err(error) = append_csv(
                                        &run.path,
                                        *address,
                                        moisture,
                                        temperature,
                                        ec,
                                        salinity,
                                        tds,
                                        run.fields,
                                    ) {
                                        let _ = tx.send(Event::Message(format!(
                                            "Could not write CSV: {error}"
                                        )));
                                    }
                                }
                            }
                            Ok(_) => {}
                            Err(error) => {
                                let _ = tx.send(Event::ReadError(*address, error));
                            }
                        }
                    }
                }
                next_poll = Instant::now() + run.interval;
            }
        }
        thread::sleep(Duration::from_millis(5));
    }
}

fn crc16(data: &[u8]) -> u16 {
    let mut crc = 0xffff;
    for byte in data {
        crc ^= *byte as u16;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xa001
            } else {
                crc >> 1
            };
        }
    }
    crc
}

fn read_registers(
    port: &mut dyn SerialPort,
    address: u8,
    start: u16,
    count: u16,
) -> Result<Vec<u16>, String> {
    let mut query = vec![
        address,
        0x03,
        (start >> 8) as u8,
        start as u8,
        (count >> 8) as u8,
        count as u8,
    ];
    let crc = crc16(&query);
    query.extend([crc as u8, (crc >> 8) as u8]);
    wait_rtu_silence(port);
    port.clear(serialport::ClearBuffer::Input)
        .map_err(|error| error.to_string())?;
    port.write_all(&query).map_err(|error| error.to_string())?;
    let mut header = [0u8; 3];
    port.read_exact(&mut header)
        .map_err(|error| error.to_string())?;
    if header[0] != address || header[1] != 0x03 {
        return Err("unexpected Modbus response header".into());
    }
    let mut tail = vec![0; header[2] as usize + 2];
    port.read_exact(&mut tail)
        .map_err(|error| error.to_string())?;
    let mut frame = header.to_vec();
    frame.extend(&tail);
    let received_crc = u16::from_le_bytes([tail[tail.len() - 2], tail[tail.len() - 1]]);
    if crc16(&frame[..frame.len() - 2]) != received_crc {
        return Err("CRC check failed".into());
    }
    if header[2] as usize != count as usize * 2 {
        return Err("unexpected register count".into());
    }
    Ok((0..count as usize)
        .map(|index| u16::from_be_bytes([tail[index * 2], tail[index * 2 + 1]]))
        .collect())
}

fn write_register(
    port: &mut dyn SerialPort,
    address: u8,
    register: u16,
    value: u16,
) -> Result<(), String> {
    let mut query = vec![
        address,
        0x06,
        (register >> 8) as u8,
        register as u8,
        (value >> 8) as u8,
        value as u8,
    ];
    let crc = crc16(&query);
    query.extend([crc as u8, (crc >> 8) as u8]);
    wait_rtu_silence(port);
    port.clear(serialport::ClearBuffer::Input)
        .map_err(|error| error.to_string())?;
    port.write_all(&query).map_err(|error| error.to_string())?;
    let mut header = [0u8; 2];
    port.read_exact(&mut header)
        .map_err(|error| error.to_string())?;
    if header[0] == address && header[1] == 0x86 {
        let mut exception = [0u8; 3];
        port.read_exact(&mut exception)
            .map_err(|error| error.to_string())?;
        let mut frame = header.to_vec();
        frame.extend(exception);
        let received_crc = u16::from_le_bytes([frame[3], frame[4]]);
        if crc16(&frame[..3]) == received_crc {
            return Err(format!(
                "sensor rejected function 0x06 with Modbus exception 0x{:02X}",
                frame[2]
            ));
        }
        return Err("sensor returned an invalid exception response CRC".into());
    }
    if header != [address, 0x06] {
        return Err(format!(
            "unexpected write response address/function: 0x{:02X}/0x{:02X}",
            header[0], header[1]
        ));
    }
    let mut tail = [0u8; 6];
    port.read_exact(&mut tail)
        .map_err(|error| error.to_string())?;
    let mut reply = header.to_vec();
    reply.extend(tail);
    if reply[..6] != query[..6] || u16::from_le_bytes([reply[6], reply[7]]) != crc16(&reply[..6]) {
        return Err("invalid write response".into());
    }
    Ok(())
}

fn read_sensor_settings(port: &mut dyn SerialPort, address: u8) -> Result<[u16; 6], String> {
    let calibration = read_registers(port, address, 0x0050, 3)?;
    let coefficients = read_registers(port, address, 0x0022, 3)?;
    let calibration: [u16; 3] = calibration
        .try_into()
        .map_err(|_| "unexpected calibration register count".to_string())?;
    let coefficients: [u16; 3] = coefficients
        .try_into()
        .map_err(|_| "unexpected coefficient register count".to_string())?;
    Ok([
        calibration[0],
        calibration[1],
        calibration[2],
        coefficients[0],
        coefficients[1],
        coefficients[2],
    ])
}

fn save_sensor_settings(
    port: &mut dyn SerialPort,
    address: u8,
    values: [u16; 6],
) -> Result<[u16; 6], String> {
    let registers = [0x0050, 0x0051, 0x0052, 0x0022, 0x0023, 0x0024];
    for (register, value) in registers.into_iter().zip(values) {
        write_register(port, address, register, value)
            .map_err(|error| format!("register 0x{register:04X} write failed: {error}"))?;
    }
    let actual = read_sensor_settings(port, address)?;
    if actual != values {
        return Err(format!(
            "sensor settings did not match the requested values (read back {actual:?})"
        ));
    }
    Ok(actual)
}

fn wait_rtu_silence(port: &dyn SerialPort) {
    // The sensor manual requires at least four character times around RTU frames.
    // 8N1 uses ten bits per character, so this leaves the bus idle for >= 40 bit times.
    let baud = port.baud_rate().unwrap_or(4800).max(1) as u64;
    let silence_us = (40_000_000 + baud - 1) / baud;
    thread::sleep(Duration::from_micros(silence_us));
}

fn create_csv(path: &str, fields: Fields) -> std::io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    let mut headers = vec!["timestamp".to_string(), "address".to_string()];
    if fields.moisture {
        headers.push("moisture_percent".into());
    }
    if fields.temperature {
        headers.push("temperature_c".into());
    }
    if fields.ec {
        headers.push("conductivity_us_cm".into());
    }
    if fields.salinity {
        headers.push("salinity_raw_value".into());
    }
    if fields.tds {
        headers.push("tds_raw_value".into());
    }
    writeln!(file, "{}", headers.join(","))?;
    file.flush()
}

fn append_csv(
    path: &str,
    address: u8,
    moisture: f32,
    temperature: f32,
    ec: u16,
    salinity: u16,
    tds: u16,
    fields: Fields,
) -> std::io::Result<()> {
    let mut file = OpenOptions::new().append(true).open(path)?;
    let mut row = vec![Local::now().to_rfc3339(), address.to_string()];
    if fields.moisture {
        row.push(format!("{moisture:.1}"));
    }
    if fields.temperature {
        row.push(format!("{temperature:.1}"));
    }
    if fields.ec {
        row.push(ec.to_string());
    }
    if fields.salinity {
        row.push(salinity.to_string());
    }
    if fields.tds {
        row.push(tds.to_string());
    }
    writeln!(file, "{}", row.join(","))
}
