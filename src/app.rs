use chrono::Local;
use eframe::egui::{Color32, TextureHandle};
use rfd::FileDialog;
use std::{
    collections::{HashSet, VecDeque},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender},
        Arc,
    },
    time::{Duration, Instant},
};

use crate::worker::{available_ports, Command, Event, RunRequest};

pub(crate) struct Sensor {
    pub(crate) address: u8,
    pub(crate) name: String,
    pub(crate) selected: bool,
    pub(crate) moisture: Option<f32>,
    pub(crate) temperature: Option<f32>,
    pub(crate) ec: Option<u16>,
    pub(crate) salinity: Option<u16>,
    pub(crate) tds: Option<u16>,
    pub(crate) color: Color32,
    pub(crate) status: String,
    pub(crate) last_read: Option<Instant>,
    pub(crate) history: VecDeque<Sample>,
}

pub(crate) struct Sample {
    pub(crate) at: Instant,
    pub(crate) moisture: f32,
    pub(crate) temperature: f32,
    pub(crate) ec: u16,
}

#[derive(Clone, Copy)]
pub(crate) struct Fields {
    pub(crate) moisture: bool,
    pub(crate) temperature: bool,
    pub(crate) ec: bool,
    pub(crate) salinity: bool,
    pub(crate) tds: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum ColorMode {
    Sensor,
    Value,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum RunMode {
    Read,
    Acquire,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum ChartValue {
    Moisture,
    Temperature,
    Ec,
}

pub(crate) struct AnnotationCategory {
    pub(crate) name: String,
    pub(crate) color: Color32,
}

pub(crate) struct Annotation {
    pub(crate) at: Instant,
    pub(crate) category: String,
    pub(crate) note: String,
    pub(crate) color: Color32,
}

pub(crate) struct Threshold {
    pub(crate) label: String,
    pub(crate) value: f32,
    pub(crate) measurement: ChartValue,
    pub(crate) color: Color32,
    pub(crate) visible: bool,
    pub(crate) auto: bool,
    pub(crate) auto_message: String,
    pub(crate) last_met_sensors: HashSet<u8>,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum ChartRange {
    TwoMinutes,
    FiveMinutes,
    TenMinutes,
    ThirtyMinutes,
    OneHour,
    AllTime,
}

impl ChartRange {
    pub(crate) fn seconds(self) -> Option<u64> {
        match self {
            Self::TwoMinutes => Some(2 * 60),
            Self::FiveMinutes => Some(5 * 60),
            Self::TenMinutes => Some(10 * 60),
            Self::ThirtyMinutes => Some(30 * 60),
            Self::OneHour => Some(60 * 60),
            Self::AllTime => None,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::TwoMinutes => "2 minutes",
            Self::FiveMinutes => "5 minutes",
            Self::TenMinutes => "10 minutes",
            Self::ThirtyMinutes => "30 minutes",
            Self::OneHour => "1 hour",
            Self::AllTime => "All time",
        }
    }
}
pub(crate) struct App {
    pub(crate) tx: Sender<Command>,
    pub(crate) events: Receiver<Event>,
    pub(crate) scan_cancel: Arc<AtomicBool>,
    pub(crate) ports: Vec<String>,
    pub(crate) selected_port: usize,
    pub(crate) baud: u32,
    pub(crate) sensors: Vec<Sensor>,
    pub(crate) scanning: bool,
    pub(crate) scan_progress: u8,
    pub(crate) fields: Fields,
    pub(crate) color_mode: ColorMode,
    pub(crate) moisture_color: Color32,
    pub(crate) temperature_color: Color32,
    pub(crate) ec_color: Color32,
    pub(crate) salinity_color: Color32,
    pub(crate) tds_color: Color32,
    pub(crate) poll_interval_ms: u64,
    pub(crate) csv_path: String,
    pub(crate) scan_port: Option<String>,
    pub(crate) chart_value: ChartValue,
    pub(crate) chart_range: ChartRange,
    pub(crate) annotation_categories: Vec<AnnotationCategory>,
    pub(crate) annotations: Vec<Annotation>,
    pub(crate) annotation_note_draft: String,
    pub(crate) selected_annotation_category: usize,
    pub(crate) annotation_popup_position: Option<eframe::egui::Pos2>,
    pub(crate) annotation_popup_time: Option<Instant>,
    pub(crate) annotation_new_category_draft: String,
    pub(crate) annotation_new_category_color: Color32,
    pub(crate) graph_hover_since: Option<Instant>,
    pub(crate) graph_help_until: Option<Instant>,
    pub(crate) graph_help_dismissed_for_hover: bool,
    pub(crate) thresholds: Vec<Threshold>,
    pub(crate) threshold_label_draft: String,
    pub(crate) threshold_value_draft: String,
    pub(crate) threshold_measurement_draft: ChartValue,
    pub(crate) threshold_color_draft: Color32,
    pub(crate) run_mode: Option<RunMode>,
    pub(crate) run_started: Option<Instant>,
    pub(crate) experiment_started: Option<Instant>,
    pub(crate) readings_captured: u64,
    pub(crate) message: String,
    pub(crate) config_current_address: String,
    pub(crate) config_new_address: String,
    pub(crate) config_baud: usize,
    pub(crate) config_change_baud: bool,
    pub(crate) settings_address: Option<u8>,
    pub(crate) calibration_temperature: String,
    pub(crate) calibration_moisture: String,
    pub(crate) calibration_ec: String,
    pub(crate) coefficient_ec: String,
    pub(crate) coefficient_salinity: String,
    pub(crate) coefficient_tds: String,
    pub(crate) calibration_busy: bool,
    pub(crate) calibration_message: String,
    pub(crate) logo: Option<TextureHandle>,
}
impl App {
    pub(crate) fn new(
        tx: Sender<Command>,
        events: Receiver<Event>,
        scan_cancel: Arc<AtomicBool>,
    ) -> Self {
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
            chart_range: ChartRange::TwoMinutes,
            annotation_categories: vec![
                AnnotationCategory {
                    name: "Observation".into(),
                    color: Color32::from_rgb(46, 125, 91),
                },
                AnnotationCategory {
                    name: "Treatment".into(),
                    color: Color32::from_rgb(139, 94, 52),
                },
                AnnotationCategory {
                    name: "Note".into(),
                    color: Color32::from_rgb(56, 99, 46),
                },
                AnnotationCategory {
                    name: "Threshold".into(),
                    color: Color32::from_rgb(176, 45, 38),
                },
            ],
            annotations: Vec::new(),
            annotation_note_draft: String::new(),
            selected_annotation_category: 0,
            annotation_popup_position: None,
            annotation_popup_time: None,
            annotation_new_category_draft: String::new(),
            annotation_new_category_color: Color32::from_rgb(46, 125, 91),
            graph_hover_since: None,
            graph_help_until: None,
            graph_help_dismissed_for_hover: false,
            thresholds: Vec::new(),
            threshold_label_draft: String::new(),
            threshold_value_draft: String::new(),
            threshold_measurement_draft: ChartValue::Moisture,
            threshold_color_draft: Color32::from_rgb(176, 45, 38),
            run_mode: None,
            run_started: None,
            experiment_started: None,
            readings_captured: 0,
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

    pub(crate) fn scan(&mut self) {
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

    pub(crate) fn selected_addresses(&self) -> Vec<u8> {
        self.sensors
            .iter()
            .filter(|sensor| sensor.selected)
            .map(|sensor| sensor.address)
            .collect()
    }

    pub(crate) fn selected_fields(&self) -> usize {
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

    pub(crate) fn start(&mut self, mode: RunMode) {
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
}
