//! Remembered settings in `%APPDATA%\BlueSync`: `devices.tsv`, one line per device
//! (`id<TAB>delay_ms<TAB>volume<TAB>on`), and `last.txt` (Theater mode 0/1, source id).

use std::collections::HashMap;
use std::path::PathBuf;

use crate::access::Device;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DeviceSettings {
    pub delay_ms: f64,
    pub volume: f32,
    /// Ticked in the app.
    pub on: bool,
}

impl Default for DeviceSettings {
    fn default() -> Self {
        Self {
            delay_ms: 0.0,
            volume: 1.0,
            on: false,
        }
    }
}

pub type Store = HashMap<String, DeviceSettings>;

fn path(file: &str) -> PathBuf {
    let base = std::env::var_os("APPDATA").unwrap_or_else(|| ".".into());
    PathBuf::from(base).join("BlueSync").join(file)
}

fn parse(text: &str) -> Store {
    text.lines()
        .filter_map(|l| {
            let mut f = l.split('\t');
            let id = f.next()?.to_string();
            let delay_ms = f.next()?.parse().ok()?;
            let volume = f.next()?.parse().ok()?;
            let on = f.next() == Some("1"); // absent in files of older versions
            let s = DeviceSettings {
                delay_ms,
                volume,
                on,
            };
            Some((id, s))
        })
        .collect()
}

fn format(store: &Store) -> String {
    store
        .iter()
        .map(|(id, s)| format!("{id}\t{}\t{}\t{}\n", s.delay_ms, s.volume, s.on as u8))
        .collect()
}

/// Missing or unreadable file: empty store (every device gets defaults).
pub fn load() -> Store {
    std::fs::read_to_string(path("devices.tsv"))
        .map(|t| parse(&t))
        .unwrap_or_default()
}

pub fn save(store: &Store) -> std::io::Result<()> {
    write("devices.tsv", &format(store))
}

/// Mode (Theater?) and capture source of the last run.
pub fn load_last() -> Option<(bool, String)> {
    let text = std::fs::read_to_string(path("last.txt")).ok()?;
    let (theater, source) = text.trim_end().split_once('\n')?;
    Some((theater == "1", source.to_string()))
}

pub fn save_last(theater: bool, source_id: &str) -> std::io::Result<()> {
    write("last.txt", &format!("{}\n{source_id}\n", theater as u8))
}

/// Devices that may control this PC: `token<TAB>ip<TAB>name` per line. The tokens are as
/// secret as everything else in the user's profile.
pub fn load_paired() -> Vec<Device> {
    let text = std::fs::read_to_string(path("paired.tsv")).unwrap_or_default();
    (text.lines())
        .filter_map(|l| {
            let mut f = l.splitn(3, '\t').map(String::from);
            let (token, ip, name) = (f.next()?, f.next()?, f.next()?);
            (token.len() == 64).then_some(Device { token, ip, name })
        })
        .collect()
}

pub fn save_paired(devices: &[Device]) -> std::io::Result<()> {
    let line = |d: &Device| format!("{}\t{}\t{}\n", d.token, d.ip, d.name);
    write("paired.tsv", &devices.iter().map(line).collect::<String>())
}

/// Is control from anywhere switched on?
pub fn load_access() -> bool {
    std::fs::read_to_string(path("access.txt")).is_ok_and(|t| t.trim() == "1")
}

pub fn save_access(on: bool) -> std::io::Result<()> {
    write("access.txt", if on { "1" } else { "0" })
}

fn write(file: &str, text: &str) -> std::io::Result<()> {
    let p = path(file);
    std::fs::create_dir_all(p.parent().unwrap_or(&p))?;
    std::fs::write(p, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_skips_bad_lines() {
        let mut s = Store::new();
        let id = r"{0.0.0.00000000}.{abc-123}";
        s.insert(
            id.into(),
            DeviceSettings {
                delay_ms: 35.5,
                volume: 0.7,
                on: true,
            },
        );
        let text = format(&s) + "garbage line\n";
        assert_eq!(parse(&text), s);
    }
}
