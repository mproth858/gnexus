//! Razer Naga V2 Pro feature reports (90-byte payload plus HID report ID).
//! Lighting, volatile DPI, and live persistent button bindings.
use hidapi::HidDevice;
use std::{thread, time::Duration};

pub const WIRED: u16 = 0x00a7;
pub const WIRELESS: u16 = 0x00a8;
pub type Report = [u8; 91];

fn packet(transaction: u8, class: u8, command: u8, size: u8, args: &[u8]) -> Report {
    assert!(args.len() <= 80 && size <= 80);
    let mut p = [0; 91];
    p[2] = transaction;
    p[6] = size;
    p[7] = class;
    p[8] = command;
    p[9..9 + args.len()].copy_from_slice(args);
    p[89] = p[3..89].iter().fold(0, |crc, byte| crc ^ byte);
    p
}

pub fn firmware(transaction: u8) -> Report {
    packet(transaction, 0, 0x81, 2, &[])
}
pub fn serial() -> Report {
    packet(0x1f, 0, 0x82, 22, &[])
}
pub fn read_serial(reply: &Report) -> Result<String, String> {
    if reply[7..9] != [0, 0x82] || reply[6] < 22 {
        return Err("Invalid Naga identity reply".into());
    }
    let bytes = &reply[9..31];
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    let bytes = &bytes[..end];
    if bytes.len() < 6 || !bytes.iter().all(|b| b.is_ascii_alphanumeric()) {
        return Err("Cannot identify the mouse for button recovery".into());
    }
    Ok(String::from_utf8(bytes.to_vec()).expect("validated ASCII"))
}
pub fn mode() -> Report {
    packet(0x1f, 0, 0x84, 2, &[])
}
pub fn set_mode(driver: bool) -> Report {
    packet(0x1f, 0, 4, 2, &[if driver { 3 } else { 0 }, 0])
}
pub fn side_plate() -> Report {
    packet(0x1f, 0, 0xb9, 1, &[])
}
pub fn dpi() -> Report {
    packet(0x1f, 4, 0x85, 7, &[0])
}
/// Input report 5 announces the sensor's current DPI after a native button
/// change. The feature getter can keep returning the last software-set value.
pub fn dpi_notification(input: &[u8]) -> Option<[u16; 2]> {
    if input.len() < 6 || input[..2] != [5, 2] {
        return None;
    }
    let dpi = [
        u16::from_be_bytes([input[2], input[3]]),
        u16::from_be_bytes([input[4], input[5]]),
    ];
    dpi.iter().all(|d| (100..=30000).contains(d)).then_some(dpi)
}
pub fn set_dpi(x: u16, y: u16) -> Report {
    let [xh, xl] = x.to_be_bytes();
    let [yh, yl] = y.to_be_bytes();
    packet(0x1f, 4, 5, 7, &[0, xh, xl, yh, yl, 0, 0])
}
pub fn read_dpi(reply: &Report) -> Result<[u16; 2], String> {
    let dpi = [
        u16::from_be_bytes([reply[10], reply[11]]),
        u16::from_be_bytes([reply[12], reply[13]]),
    ];
    if reply[7..9] != [4, 0x85] || reply[6] < 7 || dpi.iter().any(|d| !(100..=30000).contains(d)) {
        return Err("Invalid Naga DPI reply".into());
    }
    Ok(dpi)
}
pub fn stages() -> Report {
    packet(0x1f, 4, 0x86, 38, &[0])
}
pub fn stored_stages() -> Report {
    // Read only: selecting storage 1 here never writes the onboard table.
    packet(0x1f, 4, 0x86, 38, &[1])
}
pub fn set_stages(dpi: &[u16], active: usize) -> Result<Report, String> {
    if !(1..=5).contains(&dpi.len())
        || active >= dpi.len()
        || dpi.iter().any(|d| !(100..=30000).contains(d))
    {
        return Err("Invalid DPI stages".into());
    }
    let mut args = [0; 38];
    args[1] = active as u8 + 1;
    args[2] = dpi.len() as u8;
    for (i, d) in dpi.iter().enumerate() {
        let offset = 3 + i * 7;
        let [hi, lo] = d.to_be_bytes();
        args[offset..offset + 5].copy_from_slice(&[i as u8, hi, lo, hi, lo]);
    }
    Ok(packet(0x1f, 4, 6, 38, &args))
}
pub fn restore_stages(reply: &Report, current_dpi: [u16; 2]) -> Result<Report, String> {
    if reply[7..9] != [4, 0x86]
        || reply[6] < 38
        || !(1..=5).contains(&reply[11])
        || current_dpi.iter().any(|dpi| !(100..=30000).contains(dpi))
    {
        return Err("Invalid original DPI stage table".into());
    }
    for i in 0..reply[11] as usize {
        let offset = 12 + i * 7;
        for offset in [offset + 1, offset + 3] {
            if !(100..=30000).contains(&u16::from_be_bytes([reply[offset], reply[offset + 1]])) {
                return Err("Invalid original DPI stage value".into());
            }
        }
    }
    let mut args = reply[9..47].to_vec();
    args[0] = 0;
    // Firmware can retain an old selection after shortening its stage list.
    // HAL returned active=4, count=3 with three valid stage records. Preserve
    // those records, repair only the unusable selection, and let the caller
    // restore the separately captured sensor DPI after writing this table.
    if !(1..=args[2]).contains(&args[1]) {
        args[1] = (0..args[2] as usize)
            .find(|&index| {
                let offset = 3 + index * 7;
                [
                    u16::from_be_bytes([args[offset + 1], args[offset + 2]]),
                    u16::from_be_bytes([args[offset + 3], args[offset + 4]]),
                ] == current_dpi
            })
            .map_or(1, |index| index as u8 + 1);
        log::warn!(
            "Naga DPI stage {} is outside its {}-stage table; restoring stage {} and preserving {} x {} DPI",
            reply[10],
            reply[11],
            args[1],
            current_dpi[0],
            current_dpi[1]
        );
    }
    Ok(packet(0x1f, 4, 6, 38, &args))
}

/// Only call after the owner has checked that Synapse is absent and quiesced
/// host actions. A failed transaction or closed controller can leave mode 3
/// behind; that device state alone does not prove another app is running.
pub fn ensure_normal_mode(
    io: &mut dyn FnMut(Report) -> Result<Report, String>,
) -> Result<(), String> {
    match io(mode())?[9] {
        0 => return Ok(()),
        3 => (),
        other => {
            return Err(format!(
                "Naga reports unsupported device mode {other:#04x}; reconnect the mouse"
            ));
        }
    }
    // Returning to normal mode reloads firmware sensitivity. Read valid
    // originals before changing anything, including when no journal is pending.
    let original_dpi = read_dpi(&io(dpi())?)?;
    let original_stages = restore_stages(&io(stages())?, original_dpi)?;
    log::info!("Naga remains in driver mode with Synapse absent; restoring normal mode");
    let mut errors = Vec::new();
    if let Err(error) = io(set_mode(false)).and_then(|_| {
        let actual = io(mode())?[9];
        if actual == 0 {
            Ok(())
        } else {
            Err(format!(
                "Naga did not leave driver mode (reported {actual:#04x})"
            ))
        }
    }) {
        errors.push(error);
    }
    // An unsuccessful acknowledgement may still have changed the mode. Restore
    // both sensitivity values even on failure; never replay the mode write.
    for request in [original_stages, set_dpi(original_dpi[0], original_dpi[1])] {
        if let Err(error) = io(request) {
            errors.push(error);
        }
    }
    if !errors.is_empty() {
        return Err(format!(
            "Could not safely restore normal Naga mode: {}",
            errors.join("; ")
        ));
    }
    let actual_mode = io(mode())?[9];
    if actual_mode != 0 {
        return Err(format!(
            "Naga returned to device mode {actual_mode:#04x}; normal mode could not be retained"
        ));
    }
    if read_dpi(&io(dpi())?)? != original_dpi {
        return Err("Naga did not confirm its sensitivity after restoring normal mode".into());
    }
    log::info!("Naga normal mode verified and previous sensitivity restored");
    Ok(())
}

pub fn polling() -> Report {
    packet(0x1f, 0, 0x85, 1, &[])
}
pub fn set_polling(hz: u16) -> Result<Report, String> {
    let divisor = match hz {
        125 => 8,
        500 => 2,
        1000 => 1,
        _ => return Err("Unsupported Naga polling rate".into()),
    };
    Ok(packet(0x1f, 0, 5, 1, &[divisor]))
}
pub fn button(id: u8) -> Report {
    packet(0x1f, 2, 0x8c, 10, &[1, id, 0])
}
pub fn set_button(id: u8, record: [u8; 7]) -> Report {
    let mut args = [0; 10];
    args[0] = 1; // Live button table; save originals durably before writing.
    args[1] = id;
    args[3..].copy_from_slice(&record);
    packet(0x1f, 2, 0x0c, 10, &args)
}
pub fn read_button(id: u8, reply: &Report) -> Result<[u8; 7], String> {
    // The layer byte is a Hypershift flag, not always an echo of requested layer zero.
    if reply[7..9] != [2, 0x8c]
        || reply[6] < 10
        || reply[9] != 1
        || reply[10] != id
        || reply[13] > 5
    {
        return Err(format!("Invalid Naga button {id:#x} readback"));
    }
    Ok(reply[12..19].try_into().unwrap())
}
pub fn effect(transaction: u8, zone: u8) -> Report {
    packet(transaction, 0x0f, 0x82, 6, &[0, zone])
}
pub fn brightness(transaction: u8, zone: u8) -> Report {
    packet(transaction, 0x0f, 0x84, 3, &[0, zone])
}
pub fn set_brightness(transaction: u8, zone: u8, value: u8) -> Report {
    packet(transaction, 0x0f, 4, 3, &[0, zone, value])
}
pub fn color(transaction: u8, zone: u8, [r, g, b]: [u8; 3]) -> Report {
    packet(transaction, 0x0f, 2, 9, &[0, zone, 1, 0, 0, 1, r, g, b])
}
pub fn restore_effect(transaction: u8, original: &Report) -> Result<Report, String> {
    let size = original[6] as usize;
    if !(3..=80).contains(&size) || original[7..9] != [0x0f, 0x82] {
        return Err("Invalid original Razer lighting effect".into());
    }
    let mut args = original[9..9 + size].to_vec();
    args[0] = 0; // volatile storage only
    Ok(packet(transaction, 0x0f, 2, size as u8, &args))
}

fn validate(request: &Report, response: &Report, len: usize) -> Result<(), String> {
    if len != 91
        || response[0] != 0
        || response[2] != request[2]
        || response[7..9] != request[7..9]
        || response[6] > 80
        || (response[1] == 2 && response[6] < request[6])
        || response[89] != response[3..89].iter().fold(0, |crc, byte| crc ^ byte)
    {
        return Err("Mismatched or corrupt Naga reply".into());
    }
    match response[1] {
        2 => Ok(()),
        1 => Err("Razer device is busy".into()),
        3 => {
            Err("Razer command failed; wake the mouse or close competing lighting software".into())
        }
        4 => Err("Razer mouse did not respond (possibly asleep)".into()),
        5 => Err("Razer firmware does not support this command".into()),
        other => Err(format!("Unexpected Razer reply status {other}")),
    }
}

pub fn exchange(dev: &HidDevice, request: Report) -> Result<Report, String> {
    exchange_delay(dev, request, Duration::from_millis(15))
}
pub fn exchange_delay(dev: &HidDevice, request: Report, delay: Duration) -> Result<Report, String> {
    exchange_retry(
        request,
        || {
            dev.send_feature_report(&request)
                .map_err(|e| TransferError {
                    kind: Failure::transport(&e),
                    message: format!("send: {e}"),
                })?;
            // Modern receivers need a control-transfer delay. Never read input reports.
            thread::sleep(delay);
            let mut response = [0; 91];
            let len = dev
                .get_feature_report(&mut response)
                .map_err(|e| TransferError {
                    kind: Failure::transport(&e),
                    message: format!("receive: {e}"),
                })?;
            validate(&request, &response, len).map_err(|e| TransferError {
                kind: if response[1] == 1 { Failure::Busy } else { Failure::Other },
                message: format!("reply: {e}"),
            })?;
            Ok(response)
        },
        thread::sleep,
    )
}

struct TransferError {
    message: String,
    kind: Failure,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Failure {
    Timeout,
    Busy,
    Other,
}
impl Failure {
    fn transport(error: &hidapi::HidError) -> Self {
        if crate::platform::hid_timeout(error) { Self::Timeout } else { Self::Other }
    }
}
// Keep the typed OS timeout classification across the existing string-based
// control and recovery APIs. Firmware rejections and busy replies stay distinct.
const USB_TIMEOUT: &str = "Naga USB timeout";
pub(super) fn usb_timeout(error: &str) -> bool {
    error.contains(USB_TIMEOUT)
}
fn exchange_retry(
    request: Report,
    mut attempt: impl FnMut() -> Result<Report, TransferError>,
    mut pause: impl FnMut(Duration),
) -> Result<Report, String> {
    // A repeated read or volatile DPI value is idempotent. Never resend a
    // persistent binding, mode transition, polling/lighting or macro command.
    // The optional plate poll has its own schedule. A second synchronous
    // attempt here could hold up a profile switch for another USB timeout.
    let safe = (request[8] & 0x80 != 0 && request[7..9] != [0, 0xb9])
        || (request[7] == 4 && [5, 6].contains(&request[8]) && request[9] == 0);
    for index in 0..2 {
        match attempt() {
            Ok(reply) => return Ok(reply),
            Err(e) if index == 0 && safe && e.kind != Failure::Other => {
                log::warn!(
                    "Naga {:02x}/{:02x} temporary transfer failure; retrying once: {}",
                    request[7],
                    request[8],
                    e.message
                );
                pause(Duration::from_millis(60));
            }
            Err(e) => {
                let prefix = if e.kind == Failure::Timeout {
                    USB_TIMEOUT
                } else {
                    "Naga command"
                };
                return Err(format!(
                    "{prefix} {:02x}/{:02x} {}{}",
                    request[7],
                    request[8],
                    e.message,
                    if index == 1 { " (retry exhausted)" } else { "" }
                ));
            }
        }
    }
    unreachable!()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn hal_stage_reply(active: u8, storage: u8) -> Report {
        // Firmware 2.50 on HAL, captured with G Nexus closed: active=4/count=3,
        // one-based record IDs and original 3600/4600/6400-DPI stages.
        let mut args = [0; 38];
        args[..24].copy_from_slice(&[
            storage, active, 3, 1, 0x0e, 0x10, 0x0e, 0x10, 0, 0, 2, 0x11, 0xf8, 0x11, 0xf8, 0, 0,
            3, 0x19, 0x00, 0x19, 0x00, 0, 0,
        ]);
        packet(0x1f, 4, 0x86, 38, &args)
    }
    #[test]
    fn stale_stage_selection_is_repaired_without_replacing_original_stage_records() {
        for (active, dpi, expected) in [
            (4, [3200, 3200], 1),
            (4, [6400, 6400], 3),
            (0, [4600, 4600], 2),
            (2, [6400, 6400], 2),
        ] {
            for storage in [0, 1] {
                let reply = hal_stage_reply(active, storage);
                let restored = restore_stages(&reply, dpi).unwrap();
                assert_eq!(&restored[7..12], &[4, 6, 0, expected, 3]);
                assert_eq!(&restored[12..47], &reply[12..47]);
                assert_eq!(
                    restored[89],
                    restored[3..89].iter().fold(0, |crc, b| crc ^ b)
                );
            }
        }
    }
    #[test]
    fn repairing_a_selection_still_rejects_unsafe_stage_data() {
        for (offset, value) in [(6, 37), (7, 0), (11, 0), (11, 6), (13, 0xff), (15, 0)] {
            let mut reply = hal_stage_reply(4, 0);
            reply[offset] = value;
            assert!(
                restore_stages(&reply, [3200, 3200]).is_err(),
                "offset {offset} value {value}"
            );
        }
        assert!(restore_stages(&hal_stage_reply(4, 0), [0, 3200]).is_err());
    }

    #[test]
    fn transient_dpi_and_read_failures_get_one_retry_only() {
        for request in [
            set_dpi(3200, 3200),
            set_stages(&[400, 800, 1600, 3200], 3).unwrap(),
            dpi(),
            button(0x41),
        ] {
            let mut calls = 0;
            let mut pauses = 0;
            let reply = exchange_retry(
                request,
                || {
                    calls += 1;
                    if calls == 1 {
                        Err(TransferError {
                            message: "send: timeout".into(),
                            kind: Failure::Timeout,
                        })
                    } else {
                        Ok(request)
                    }
                },
                |delay| {
                    assert_eq!(delay, Duration::from_millis(60));
                    pauses += 1;
                },
            )
            .unwrap();
            assert_eq!(reply, request);
            assert_eq!((calls, pauses), (2, 1));
        }
        let mut calls = 0;
        let error = exchange_retry(
            set_dpi(3200, 3200),
            || {
                calls += 1;
                Err(TransferError {
                    message: "receive: timeout".into(),
                    kind: Failure::Timeout,
                })
            },
            |_| {},
        )
        .unwrap_err();
        assert_eq!(calls, 2);
        assert!(error.contains("04/05 receive"));
        assert!(error.contains("retry exhausted"));
    }
    #[test]
    fn plate_polls_uncertain_writes_and_permanent_failures_are_not_replayed() {
        for request in [
            side_plate(),
            set_button(0x41, [2, 2, 0, 0x69, 0, 0, 0]),
            set_mode(false),
            set_brightness(0x1f, 4, 255),
            set_polling(500).unwrap(),
        ] {
            let mut calls = 0;
            let error = exchange_retry(
                request,
                || {
                    calls += 1;
                    Err(TransferError {
                        message: "send: timeout".into(),
                        kind: Failure::Timeout,
                    })
                },
                |_| panic!("No retry for this write"),
            )
            .unwrap_err();
            assert_eq!(calls, 1);
            assert!(error.contains("send: timeout"));
        }
        let mut calls = 0;
        assert!(
            exchange_retry(
                set_dpi(3200, 3200),
                || {
                    calls += 1;
                    Err(TransferError {
                        message: "unsupported".into(),
                        kind: Failure::Other,
                    })
                },
                |_| panic!("No retry for unsupported commands")
            )
            .is_err()
        );
        assert_eq!(calls, 1);
    }
    #[test]
    fn timeout_detection_handles_native_and_c_backend_errors() {
        assert!(crate::platform::hid_timeout(&hidapi::HidError::IoError {
            error: std::io::ErrorKind::TimedOut.into()
        }));
        #[cfg(windows)]
        {
            assert!(crate::platform::hid_timeout(&hidapi::HidError::IoError {
                error: std::io::Error::from_raw_os_error(121)
            }));
            assert!(crate::platform::hid_timeout(
                &hidapi::HidError::HidApiError {
                    message: "HidD_SetFeature: (0x00000079) localized text".into()
                }
            ));
        }
        assert!(!crate::platform::hid_timeout(
            &hidapi::HidError::HidApiError {
                message: "HidD_SetFeature: (0x00000005) access denied".into()
            }
        ));
    }
    #[test]
    fn dpi_notifications_require_complete_valid_sensor_values() {
        assert_eq!(dpi_notification(&[5, 2, 1, 144, 1, 144]), Some([400, 400]));
        assert_eq!(
            dpi_notification(&[5, 2, 25, 0, 25, 0, 0, 0]),
            Some([6400, 6400])
        );
        for report in [
            &[5, 2, 1, 144][..],
            &[5, 0x3a, 1, 144, 1, 144],
            &[4, 2, 1, 144, 1, 144],
            &[5, 2, 0, 0, 1, 144],
            &[5, 2, 1, 144, 255, 255],
        ] {
            assert_eq!(dpi_notification(report), None);
        }
    }
    #[test]
    fn lighting_packets_have_correct_offsets_and_volatile_storage() {
        let p = color(0x1f, 4, [1, 2, 3]);
        assert_eq!(&p[6..18], &[9, 15, 2, 0, 4, 1, 0, 0, 1, 1, 2, 3]);
        assert_eq!(p[89], p[3..89].iter().fold(0, |a, b| a ^ b));
        for p in [color(0x1f, 5, [4, 5, 6]), set_brightness(0x1f, 4, 255)] {
            assert_eq!(p[9], 0);
        }
    }
    #[test]
    fn rejects_stale_truncated_corrupt_and_failed_replies() {
        let req = firmware(0x1f);
        let mut reply = req;
        reply[1] = 2;
        assert!(validate(&req, &reply, 91).is_ok());
        assert!(validate(&req, &reply, 90).is_err());
        reply[2] = 0x3f;
        assert!(validate(&req, &reply, 91).is_err());
        reply = req;
        reply[1] = 2;
        reply[9] = 7;
        assert!(validate(&req, &reply, 91).is_err());
        reply = req;
        reply[1] = 4;
        assert!(validate(&req, &reply, 91).is_err());
    }
    #[test]
    fn restoring_a_snapshot_cannot_write_flash_or_other_command_classes() {
        let mut reply = effect(0x1f, 5);
        reply[9] = 1;
        reply[11] = 3;
        let restore = restore_effect(0x1f, &reply).unwrap();
        assert_eq!(&restore[7..12], &[15, 2, 0, 5, 3]);
        reply[6] = 81;
        assert!(restore_effect(0x1f, &reply).is_err());
        reply[6] = 6;
        reply[7] = 4;
        assert!(restore_effect(0x1f, &reply).is_err());
    }
    #[test]
    fn dpi_is_volatile_but_buttons_use_the_live_persistent_table() {
        let p = set_stages(&[400, 800, 1600], 2).unwrap();
        assert_eq!(&p[9..17], &[0, 3, 3, 0, 1, 144, 1, 144]);
        assert!(set_stages(&[99], 0).is_err());
        assert!(set_stages(&[800], 1).is_err());
        for p in [set_dpi(800, 1600), p] {
            assert_eq!(p[9], 0);
            assert_eq!(p[89], p[3..89].iter().fold(0, |a, b| a ^ b));
        }
        let binding = set_button(0x40, [2, 2, 0, 0x68, 0, 0, 0]);
        assert_eq!(binding[9], 1);
        assert_eq!(binding[89], binding[3..89].iter().fold(0, |a, b| a ^ b));
        assert!(set_polling(250).is_err());
        let mut r = button(0x40);
        r[12..19].copy_from_slice(&[2, 2, 0, 4, 0, 0, 0]);
        r[11] = 1;
        assert_eq!(read_button(0x40, &r).unwrap(), [2, 2, 0, 4, 0, 0, 0]);
        assert!(read_button(0x41, &r).is_err());
    }
}
