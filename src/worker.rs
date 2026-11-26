use serialport::{DataBits, Parity, SerialPort, StopBits};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

use crate::{
    app::{Fields, RunMode},
    csv::{append_csv, create_csv},
};

pub(crate) struct RunRequest {
    pub(crate) mode: RunMode,
    pub(crate) sensors: Vec<u8>,
    pub(crate) fields: Fields,
    pub(crate) interval: Duration,
    pub(crate) path: String,
}

pub(crate) enum Command {
    Scan(String, u32),
    Run(RunRequest),
    UpdateInterval(Duration),
    Stop,
    Configure(u8, u8, Option<u8>),
    ReadSensorSettings(u8),
    SaveSensorSettings(u8, [u16; 6]),
}

pub(crate) enum Event {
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
pub(crate) fn available_ports() -> Vec<String> {
    serialport::available_ports()
        .map(|ports| ports.into_iter().map(|port| port.port_name).collect())
        .unwrap_or_default()
}
pub(crate) fn worker(rx: Receiver<Command>, tx: Sender<Event>, scan_cancel: Arc<AtomicBool>) {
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
