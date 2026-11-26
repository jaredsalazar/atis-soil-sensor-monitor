# Soil Sensor Monitor

A Windows desktop application for Advanced Telemetry Integrated Solutions (ATIS) that reads SN-3000-ECTH-N01 soil sensors through a USB-to-RS485 adapter. It polls multiple configured Modbus RTU addresses, displays moisture, temperature, conductivity, salinity, and TDS, and appends timestamped readings to CSV. The UI uses the supplied ATIS compact logo, app icon, and brand palette, with Inter when installed and Arial as the Windows fallback.

## Run

Install Rust (Cargo), then from this folder run:

```powershell
cargo run --release
```

Select the adapter COM port and sensor baud rate (factory default 4800), then choose **Scan sensors**. The app checks addresses 1–254 on the selected port, shows progress, and can cancel the scan. It reports either the discovered sensors or that none responded. Select sensors and reading values, optionally set colors by sensor or by value, then choose **Read sensors** for live display or **Acquire data** to choose a new CSV file and save readings. Each acquisition creates its own CSV with a header matching the selected values; an existing file cannot be selected. Adjust the polling interval while running. **Stop and save** stops after the current poll cycle has completed, with each CSV row already flushed to disk.

While reading or acquiring, a trend plot shows the last two minutes for selected sensors. Sensor status shows the last response age, and marks stale or unanswered sensors.

Each detected sensor has a settings button. Its dialog reads calibration values and the EC temperature, salinity, and TDS coefficients (registers 0x0050–0x0052 and 0x0022–0x0024), and can save updates with readback verification. The manual maps the EC coefficient to 0.0–10.0% and salinity/TDS coefficients to 0.00–1.00. Calibration temperature and moisture are displayed as decimals and stored in tenths; conductivity is stored as a whole number. The manual marks these registers read/write but documents only Modbus function 0x03 in its protocol section; saving uses standard function 0x06 and may be rejected by sensor firmware that does not implement that write function. A failed save reports the register/error; if a multi-value save fails partway through, earlier values may already have been written. Salinity and TDS units are not specified by the manual.

## Sensor protocol implemented

- Modbus RTU, 8 data bits, no parity, 1 stop bit; baud rates 2400, 4800, or 9600.
- Function 0x03 reads holding registers 0x0000–0x0004.
- Moisture is register 0x0000 divided by 10 (%), temperature is signed register 0x0001 divided by 10 (°C), conductivity is register 0x0002 (µS/cm), and salinity/TDS are raw values from registers 0x0003/0x0004 because the manual does not specify their units.
- CRC16/Modbus is checked on responses. Default sensor address is 1; addresses on a shared bus must be unique.
- The manual's register table maps the device address to 0x07D0 and baud rate to 0x07D1. Address/baud registers are marked read/write, but its protocol section only documents function 0x03; this app uses standard Modbus function 0x06 for writes and verifies the new settings with a function 0x03 readback. Configure with only one sensor connected, as the manual directs. If function 0x06 is rejected, use the vendor configuration software or ask the vendor which write function their firmware supports.
- Do not use releases built before this correction for address configuration: they mistakenly wrote to calibration registers 0x0050/0x0051. If you used an earlier release, verify/restore calibration with the vendor configuration tool before relying on measurements.

Wiring from the manual: brown = DC positive (4.5–30 V), black = ground, yellow = RS485 A, blue = RS485 B. Ensure A/B polarity and common-bus address uniqueness.
