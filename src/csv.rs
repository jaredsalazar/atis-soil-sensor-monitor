use chrono::Local;
use std::{fs::OpenOptions, io::Write};

use crate::app::Fields;

pub(crate) fn create_csv(path: &str, fields: Fields) -> std::io::Result<()> {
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

pub(crate) fn append_csv(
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
