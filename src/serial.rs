//! A serial line (COM port, `/dev/ttyUSB0`) as a terminal session.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use serialport::{DataBits, FlowControl, Parity, SerialPort, StopBits};

use crate::config::Session;

pub const BAUDS: &[u32] = &[
    1200, 2400, 4800, 9600, 19200, 38400, 57600, 115200, 230400, 460800, 921600,
];
pub const PARITIES: &[&str] = &["none", "odd", "even"];
pub const FLOWS: &[&str] = &["none", "software", "hardware"];

pub struct SerialLine {
    pub port: String,
    pub baud: u32,
    pub data_bits: u8,
    pub parity: String,
    pub stop_bits: u8,
    pub flow: String,
}

impl SerialLine {
    pub fn from_session(session: &Session) -> Result<Self> {
        let line = Self {
            port: session.serial_port.trim().to_string(),
            baud: session.baud,
            data_bits: session.data_bits,
            parity: session.parity.clone(),
            stop_bits: session.stop_bits,
            flow: session.flow.clone(),
        };
        line.check()?;
        Ok(line)
    }

    pub fn check(&self) -> Result<()> {
        if self.port.is_empty() {
            bail!("serial port is empty");
        }
        if self.port.starts_with('-') || self.port.chars().any(char::is_control) {
            bail!("serial port has characters that are not allowed");
        }
        if !(50..=4_000_000).contains(&self.baud) {
            bail!("baud rate must be 50-4000000");
        }
        if !(5..=8).contains(&self.data_bits) {
            bail!("data bits must be 5-8");
        }
        if !matches!(self.stop_bits, 1 | 2) {
            bail!("stop bits must be 1 or 2");
        }
        if !PARITIES.contains(&self.parity.as_str()) {
            bail!("unknown parity");
        }
        if !FLOWS.contains(&self.flow.as_str()) {
            bail!("unknown flow control");
        }
        Ok(())
    }

    pub fn open(&self) -> Result<Box<dyn SerialPort>> {
        self.check()?;
        serialport::new(&self.port, self.baud)
            .data_bits(match self.data_bits {
                5 => DataBits::Five,
                6 => DataBits::Six,
                7 => DataBits::Seven,
                _ => DataBits::Eight,
            })
            .parity(match self.parity.as_str() {
                "odd" => Parity::Odd,
                "even" => Parity::Even,
                _ => Parity::None,
            })
            .stop_bits(if self.stop_bits == 2 {
                StopBits::Two
            } else {
                StopBits::One
            })
            .flow_control(match self.flow.as_str() {
                "software" => FlowControl::Software,
                "hardware" => FlowControl::Hardware,
                _ => FlowControl::None,
            })
            // The reader wakes up this often to see whether the tab was closed.
            .timeout(Duration::from_millis(100))
            .open()
            .with_context(|| format!("cannot open {}", self.port))
    }
}

/// Ports that exist now, for the list in the session dialog.
pub fn ports() -> Vec<String> {
    let mut found: Vec<String> = serialport::available_ports()
        .map(|list| list.into_iter().map(|p| p.port_name).collect())
        .unwrap_or_default();
    #[cfg(unix)]
    if let Ok(dir) = std::fs::read_dir("/dev") {
        for entry in dir.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if ["ttyUSB", "ttyACM", "ttyS", "cu.usb", "tty.usb"]
                .iter()
                .any(|p| name.starts_with(p))
            {
                found.push(format!("/dev/{name}"));
            }
        }
    }
    found.sort();
    found.dedup();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line() -> SerialLine {
        SerialLine {
            port: "/dev/ttyUSB0".into(),
            baud: 9600,
            data_bits: 8,
            parity: "none".into(),
            stop_bits: 1,
            flow: "none".into(),
        }
    }

    #[test]
    fn settings_are_checked() {
        assert!(line().check().is_ok());
        for bad in [
            SerialLine {
                port: "".into(),
                ..line()
            },
            SerialLine {
                port: "-x".into(),
                ..line()
            },
            SerialLine { baud: 5, ..line() },
            SerialLine {
                data_bits: 9,
                ..line()
            },
            SerialLine {
                parity: "mark".into(),
                ..line()
            },
            SerialLine {
                stop_bits: 3,
                ..line()
            },
        ] {
            assert!(bad.check().is_err());
        }
    }
}
