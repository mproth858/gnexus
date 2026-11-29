//! PCsensor FS22 single pedal. The switch uses slot 2 of the three-slot protocol.
use crate::keycode::{HidUsage, KeyChord, KeyCode, MouseButton};
use crate::profiles::format::ActionDto;
use hidapi::HidDevice;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

pub const SLOT: u8 = 2;
const MAX_SEQUENCE: usize = 38;
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Assignment {
    Sequence { sequence: Vec<String> },
    Action(ActionDto),
}

impl Assignment {
    pub fn record(&self) -> Result<Vec<u8>, String> {
        let mut data = vec![8, 0, 0, 0, 0, 0, 0, 0];
        match self {
            Self::Action(ActionDto::Chord(keys) | ActionDto::GameCommand { keys, .. }) => {
                let chord = KeyChord::parse(keys).ok_or("Unknown pedal key or shortcut")?;
                data[1] = 1;
                for key in chord.keys() {
                    match key.hid() {
                        HidUsage::Key(code) if data[3] == 0 => data[3] = code,
                        HidUsage::Modifier(mask) => data[2] |= mask,
                        _ => {
                            return Err(
                                "Choose one key with optional modifiers, or a key sequence.".into(),
                            );
                        }
                    }
                }
            }
            Self::Action(ActionDto::Mouse { mouse }) => {
                data[1] = 2;
                data[4] = match MouseButton::parse(mouse).ok_or("Unknown mouse button")? {
                    MouseButton::Left => 1,
                    MouseButton::Right => 2,
                    MouseButton::Middle => 4,
                    MouseButton::Back | MouseButton::Forward => {
                        return Err("Choose Back or Forward in Web browsing.".into());
                    }
                };
            }
            Self::Action(ActionDto::Wheel {
                wheel,
                horizontal: false,
            }) if *wheel != 0 && (-127..=127).contains(wheel) => {
                data[1] = 2;
                data[7] = *wheel as i8 as u8;
            }
            Self::Sequence { sequence } if (1..=MAX_SEQUENCE).contains(&sequence.len()) => {
                data = vec![(sequence.len() + 2) as u8, 4];
                for key in sequence {
                    let Some(HidUsage::Key(usage)) = KeyCode::parse(key).map(KeyCode::hid) else {
                        return Err(format!(
                            "Use individual keyboard keys in a sequence. Unknown or unsupported key: {key}"
                        ));
                    };
                    data.push(usage);
                }
            }
            Self::Sequence { .. } => {
                return Err("Choose 1 to 38 keys for the pedal sequence.".into());
            }
            _ => {
                return Err(
                    "Choose a keyboard shortcut, mouse click, vertical scroll or key sequence."
                        .into(),
                );
            }
        }
        Ok(data)
    }
}

pub fn restorable(data: &[u8]) -> bool {
    if data.len() < 2 || usize::from(data[0]) != data.len() {
        return false;
    }
    match data[1] {
        0 => data.len() == 8 && data[2..].iter().all(|b| *b == 0),
        1 | 0x81 => matches!(data.len(), 4 | 8) && data[4..].iter().all(|b| *b == 0),
        2 | 3 => data.len() == 8 && data[4] <= 31,
        4 => (3..=40).contains(&data.len()),
        _ => false,
    }
}
fn normalized(data: &[u8]) -> &[u8] {
    if restorable(data) && matches!(data[1], 1 | 0x81) {
        &data[1..4]
    } else {
        data
    }
}
pub fn equivalent(a: &[u8], b: &[u8]) -> bool {
    normalized(a) == normalized(b)
}

pub fn label(data: &[u8]) -> String {
    if data.len() < 2 {
        return "Unknown".into();
    }
    match data[1] {
        0 => "Unassigned".into(),
        1 | 0x81 if restorable(data) => {
            let mut names: Vec<String> = (0..8)
                .filter(|i| data[2] & (1 << i) != 0)
                .filter_map(|i| KeyCode::from_hid(HidUsage::Modifier(1 << i)))
                .map(|k| k.name().into())
                .collect();
            if data[3] != 0 {
                names.push(
                    KeyCode::from_hid(HidUsage::Key(data[3]))
                        .map(|k| k.name().to_owned())
                        .unwrap_or_else(|| format!("Key {:#04x}", data[3])),
                );
            }
            if names.is_empty() {
                "Unassigned".into()
            } else {
                names.join(" + ")
            }
        }
        4 => format!("Key sequence ({} keys)", data.len() - 2),
        2 if data.len() == 8 && data[7] != 0 => {
            if (data[7] as i8) > 0 {
                "Scroll up".into()
            } else {
                "Scroll down".into()
            }
        }
        2 if data.len() == 8 => match data[4] {
            1 => "Left click",
            2 => "Right click",
            4 => "Middle click",
            8 => "Double click",
            _ => "Mouse action",
        }
        .into(),
        _ => "Custom onboard assignment".into(),
    }
}

pub trait Transport {
    fn send(&self, payload: [u8; 8]) -> Result<(), String>;
    fn receive(&self, timeout: Duration) -> Result<[u8; 8], String>;
}
impl Transport for HidDevice {
    fn send(&self, payload: [u8; 8]) -> Result<(), String> {
        // The unnumbered output report on HAL needs HIDAPI's leading zero.
        let mut report = [0u8; 9];
        report[1..].copy_from_slice(&payload);
        let n = self.write(&report).map_err(|e| e.to_string())?;
        if n != report.len() {
            return Err("Incomplete FS22 USB write".into());
        }
        std::thread::sleep(Duration::from_millis(30));
        Ok(())
    }
    fn receive(&self, timeout: Duration) -> Result<[u8; 8], String> {
        let mut report = [0u8; 8];
        match self
            .read_timeout(&mut report, timeout.as_millis().min(600) as i32)
            .map_err(|e| e.to_string())?
        {
            8 => Ok(report),
            0 => Err("FS22 did not reply".into()),
            _ => Err("Incomplete FS22 report".into()),
        }
    }
}
pub fn read(io: &impl Transport) -> Result<Vec<u8>, String> {
    io.send([1, 0x82, 8, SLOT, 0, 0, 0, 0])?;
    let deadline = Instant::now() + Duration::from_millis(600);
    let next = || {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            Err("FS22 read timed out".into())
        } else {
            io.receive(left)
        }
    };
    let first = loop {
        let packet = next()?;
        if !packet.starts_with(&[0x81, 0x55]) {
            break packet;
        }
    };
    let len = usize::from(first[0]);
    if !(2..=255).contains(&len) {
        return Err("Invalid FS22 assignment length".into());
    }
    let mut data = first.to_vec();
    while data.len() < len {
        data.extend_from_slice(&next()?);
    }
    data.truncate(len);
    Ok(data)
}
pub fn write_verified(io: &impl Transport, record: &[u8]) -> Result<Vec<u8>, String> {
    if !restorable(record) {
        return Err("Unsupported FS22 record".into());
    }
    io.send([1, 0x81, record[0], SLOT, 0, 0, 0, 0])?;
    for chunk in record.chunks(8) {
        let mut packet = [0; 8];
        packet[..chunk.len()].copy_from_slice(chunk);
        io.send(packet)?;
    }
    let actual = read(io)?;
    if !equivalent(&actual, record) {
        return Err("The pedal readback did not match the requested assignment.".into());
    }
    Ok(actual)
}
