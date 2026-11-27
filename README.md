# ATIS Soil Sensor Monitor

ATIS Soil Sensor Monitor is a Windows desktop application for reading SN-3000-ECTH-N01 soil sensors over RS-485 using Modbus RTU. It can monitor multiple sensors on one bus when each sensor has a unique Modbus address.

> Hardware note: the app builds successfully, but sensor communication has not been verified with the target sensors and USB-to-RS485 adapter in this session.

## Features

- Scan Modbus addresses 1–254 and show detected sensors.
- Select sensors and measurement values for the workspace.
- Preview live readings without saving, or record readings to a new CSV file.
- Adjust the polling interval with presets or a slider while reading.
- View moisture, temperature, or conductivity trends over selectable time ranges, including all readings collected in the current app session.
- Scrub the graph to inspect readings and time across selected sensors.
- Right-click a point on the graph to add a categorized, colored, time-stamped annotation. Hover for five seconds to see the annotation hint. Annotations and categories last for the current app session and are not included in the sensor CSV.
- Add multiple horizontal graph thresholds, toggle their visibility, and optionally create an annotation when a sensor reaches or rises above a threshold. Automatic annotations rearm after the reading falls below it.
- Inspect and update calibration values and derived-value coefficients from each sensor's settings dialog.

## Build and run

Install the stable Rust toolchain with Cargo and the Windows C++ build tools required by your Rust target. Open a PowerShell terminal in the repository folder and run:

```powershell
cargo run --release
```

To build without starting the application:

```powershell
cargo build --release --locked
```

The release executable is written to `target/release/soil-rs485-monitor.exe`.

## Connect sensors

1. Wire the adapter and sensors according to the sensor manual. The documented wire colors are brown = DC positive (4.5–30 V), black = ground, yellow = RS-485 A, and blue = RS-485 B.
2. Give each sensor on the shared bus a unique address. The factory default address is 1; configure sensors individually as described in the manual and the app's advanced configuration section.
3. Connect the USB-to-RS485 adapter, select its COM port and the sensor baud rate (2400, 4800, or 9600; factory default 4800), then select **Scan sensors**. A full address scan can take about 20–25 seconds.
4. Select the sensors and values to display. Choose **Live preview** to view readings without saving or **Record to CSV** to choose a new CSV destination and begin recording. Select **Stop** to finish.

If multiple sensors are connected, verify that their addresses are unique and that A/B polarity, power, baud rate, and ground reference are correct. If only one address is found, test each sensor individually at its configured address.

## Measurement and register notes

- Modbus RTU uses 8 data bits, no parity, and 1 stop bit.
- Function 0x03 reads holding registers 0x0000–0x0004.
- Moisture is register 0x0000 divided by 10 (%); temperature is signed register 0x0001 divided by 10 (°C); conductivity is register 0x0002 (µS/cm).
- Salinity and TDS are displayed as raw values from registers 0x0003 and 0x0004 because the manual does not specify their units.
- The manual recommends soil moisture above about 20% for representative soil conductivity readings. Shade the sensor from direct sunlight to reduce heating that can affect temperature readings.
- Calibration values are in registers 0x0050–0x0052 and coefficients in 0x0022–0x0024. The app displays moisture and temperature calibrations as decimals (stored in tenths), conductivity as a whole number, EC coefficient as a percentage, and salinity/TDS coefficients as factors.
- The register table marks address 0x07D0 and baud 0x07D1 as read/write, while the protocol section documents only function 0x03. The app uses standard function 0x06 for configuration writes and verifies them with readback. Configure with only one sensor connected. Firmware may reject function 0x06; use the vendor configuration software or ask the vendor which write function is supported.
- Releases built before the address-register correction mistakenly wrote address configuration to calibration registers 0x0050/0x0051. If an earlier release was used, verify or restore calibration with the vendor tool before relying on measurements.

## Repository notes

- Annotations, categories, and threshold definitions are held in memory for the current app session. They are not included in the sensor CSV and reset when the app closes.
- `Cargo.lock` is committed so application builds can use locked dependency versions.
- Build outputs, local IDE files, and generated `soil_readings*.csv` files are excluded by `.gitignore`.
- No license is included yet. Decide the code and supplied ATIS branding/assets licensing before distributing or accepting contributions through a public repository.
