//! HID++ 2.0 over hidapi: request / reply on the receiver's (or the cable's)
//! long-report collection, and onboard memory read / write.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

use hidapi::{HidApi, HidDevice};
use logi_hidpp::features as f;
use logi_hidpp::{DIRECT, Message, Request};

const LOGITECH: u16 = 0x046D;
/// Normal reply timeout (a wireless mouse answers in a few ms).
pub const TIMEOUT: Duration = Duration::from_millis(400);
/// While looking for devices: most indices behind a receiver are empty.
const PROBE_TIMEOUT: Duration = Duration::from_millis(120);

/// One HID++ device: the open collection + its device index.
pub struct Link {
    pub dev: HidDevice,
    /// Separate long-report collection on Windows audio devices. Both handles
    /// belong to this link's worker; other devices keep their single handle.
    pub long_report: Option<HidDevice>,
    pub index: u8,
    pub timeout: Duration,
    /// HID++ software id of our requests (tools use another one than G13 Studio).
    pub sw_id: u8,
    /// Notifications (software id 0) received while waiting for a reply: kept for [`Link::event`].
    pub events: RefCell<VecDeque<Event>>,
}

/// A notification of the device: (feature index, function / event number, data).
pub type Event = (u8, u8, [u8; 16]);

impl Link {
    /// Send a request and wait for its own answer (other programs' replies are skipped).
    pub fn call(&self, feature_index: u8, function: u8, params: &[u8]) -> Result<[u8; 16], String> {
        let req = Request::new(self.index, feature_index, function, params).with_sw_id(self.sw_id);
        self.exchange(&req, &req.to_bytes())
    }

    /// Some audio devices use the seven-byte form for their control fields.
    /// Keep the same reply matching/event queue as the existing long transport.
    pub fn call_short(&self, feature_index: u8, function: u8, params: &[u8]) -> Result<[u8; 16], String> {
        if params.len() > 3 { return Err("A short HID++ request holds at most three parameters".into()); }
        let req = Request::new(self.index, feature_index, function, params).with_sw_id(self.sw_id);
        let bytes = req.to_short_bytes().ok_or("Short HID++ request would truncate parameters")?;
        self.exchange(&req, &bytes)
    }

    fn exchange(&self, req: &Request, bytes: &[u8]) -> Result<[u8; 16], String> {
        let writer = if bytes[0] == logi_hidpp::REPORT_LONG { self.long_report.as_ref().unwrap_or(&self.dev) } else { &self.dev };
        writer.write(bytes).map_err(|e| format!("Write failed: {e}"))?;
        let deadline = Instant::now() + self.timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err("No response".into());
            }
            let Some(msg) = self.read_report(left)? else { continue };
            self.keep_event(&msg);
            if !req.matches(&msg) {
                continue;
            }
            return match msg {
                Message::Reply { data, .. } => Ok(data),
                Message::Error { code, .. } => Err(format!("HID++ error: {code:?}")),
                Message::Error10 { code, .. } => Err(format!("HID++ 1.0 error (0x{code:02X})")),
                Message::Other { .. } => continue,
            };
        }
    }

    fn read_report(&self, wait: Duration) -> Result<Option<Message>, String> {
        read_reports(wait, self.long_report.is_some(), |long, buf, timeout| {
            let reader = if long { self.long_report.as_ref().unwrap() } else { &self.dev };
            reader.read_timeout(buf, timeout).map_err(|e| format!("Read failed: {e}"))
        })
    }

    fn keep_event(&self, msg: &Message) {
        if let Message::Reply { device, feature_index, function, sw_id: 0, data } = *msg
            && device == self.index
        {
            let mut q = self.events.borrow_mut();
            if q.len() < 256 {
                q.push_back((feature_index, function, data));
            }
        }
    }

    /// Next notification of the device, waiting up to `wait` for one.
    pub fn event(&self, wait: Duration) -> Option<Event> {
        if let Some(e) = self.events.borrow_mut().pop_front() {
            return Some(e);
        }
        let msg = self.read_report(wait).ok()??;
        self.keep_event(&msg);
        self.events.borrow_mut().pop_front()
    }

    /// Index of feature `id`, if the device has it.
    pub fn feature(&self, id: u16) -> Option<u8> {
        let d = self.call(0, 0, &id.to_be_bytes()).ok()?;
        f::root_get_feature(&d).map(|r| r.index)
    }

    pub fn name(&self) -> Option<String> {
        let i = self.feature(f::DEVICE_NAME)?;
        let len = self.call(i, 0, &[]).ok()?[0] as usize;
        let mut bytes = Vec::new();
        while bytes.len() < len {
            let d = self.call(i, 1, &[bytes.len() as u8]).ok()?;
            bytes.extend_from_slice(&d[..(len - bytes.len()).min(16)]);
        }
        Some(String::from_utf8_lossy(&bytes).trim_end_matches('\0').to_string())
    }

    /// Read a whole sector of the onboard memory (feature index `oi` = 0x8100).
    pub fn read_sector(&self, oi: u8, sector: u16, size: u16) -> Result<Vec<u8>, String> {
        let mut data = vec![0u8; size as usize];
        let mut offset = 0u16;
        while offset < size {
            // a read must stay inside the sector: the last one overlaps
            let at = offset.min(size - 16);
            let d = self.call(oi, 5, &[(sector >> 8) as u8, sector as u8, (at >> 8) as u8, at as u8])?;
            data[at as usize..at as usize + 16].copy_from_slice(&d);
            offset += 16;
        }
        Ok(data)
    }

    /// Write a whole sector (address, 16-byte chunks, end), then read it back
    /// and compare. Factory sectors (0x0100+) are refused.
    pub fn write_sector(&self, oi: u8, sector: u16, data: &[u8]) -> Result<(), String> {
        if sector >= 0x0100 {
            return Err("Factory sector: write refused".into());
        }
        let len = data.len() as u16;
        self.call(oi, 6, &[(sector >> 8) as u8, sector as u8, 0, 0, (len >> 8) as u8, len as u8])?;
        for chunk in data.chunks(16) {
            self.call(oi, 7, chunk)?;
        }
        self.call(oi, 8, &[])?;
        let back = self.read_sector(oi, sector, len)?;
        if back != data {
            return Err(format!("Sector 0x{sector:04X}: readback does not match"));
        }
        Ok(())
    }
}

/// A short request may receive a long reply (and vice versa). Poll both
/// collections within one deadline, keeping the single-collection path intact.
fn read_reports(wait: Duration, split: bool, mut read: impl FnMut(bool, &mut [u8], i32) -> Result<usize, String>) -> Result<Option<Message>, String> {
    // event(Duration::ZERO) drains mouse input after the first notification;
    // preserve its original minimum one-millisecond read.
    let deadline = Instant::now() + wait.max(Duration::from_millis(1));
    let mut buf = [0; 64];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() { return Ok(None); }
        let n = read(false, &mut buf, if split { 0 } else { left.as_millis().max(1) as i32 })?;
        if n > 0 { return Ok(Message::parse(&buf[..n])); }
        if !split { return Ok(None); }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() { return Ok(None); }
        let n = read(true, &mut buf, left.as_millis().clamp(1, 5) as i32)?;
        if n > 0 { return Ok(Message::parse(&buf[..n])); }
    }
}

/// A mouse found on a receiver or a cable.
pub struct Mouse {
    pub link: Link,
    pub name: String,
    pub product_id: u16,
}

/// Every HID++ 2.0 device with onboard profiles (gaming mice) currently reachable.
pub fn find_mice(api: &HidApi) -> Vec<Mouse> {
    let mut out = Vec::new();
    // Never probe the wired G915 as a gaming mouse. It also advertises
    // onboard profiles and would otherwise receive seven probes per scan.
    for info in api.device_list().filter(|d| d.vendor_id() == LOGITECH
        && d.product_id() != crate::keyboard::G915_USB) {
        if info.usage_page() != 0xFF00 || info.usage() != 0x0002 {
            continue;
        }
        let Ok(mut dev) = info.open_device(api) else { continue };
        for index in [DIRECT, 1, 2, 3, 4, 5, 6] {
            let mut link = Link { dev, long_report: None, index, timeout: PROBE_TIMEOUT, sw_id: logi_hidpp::SW_ID, events: RefCell::default() };
            let is_mouse = link.call(0, 1, &[0, 0, 0x5A]).is_ok_and(|d| d[0] >= 2) && {
                link.timeout = TIMEOUT;
                // Gaming keyboards also expose onboard profiles (e.g. G915).
                link.feature(f::ONBOARD_PROFILES).is_some() && link.feature(f::ADJUSTABLE_DPI).is_some()
            };
            if is_mouse {
                let name = link.name().unwrap_or_else(|| "Mouse".into());
                out.push(Mouse { link, name, product_id: info.product_id() });
                break;
            }
            dev = link.dev;
        }
    }
    out
}

#[cfg(test)]
mod report_tests {
    use super::*;

    #[test]
    fn short_microphone_query_reads_its_long_reply_from_the_other_collection() {
        // HAL capture: gain request 10 ff 0d 2b 00 01 00; reply on usage 0702.
        let request = Request::new(DIRECT, 13, 2, &[0, 1]).with_sw_id(11);
        let mut reads = Vec::new();
        let message = read_reports(Duration::from_millis(50), true, |long, buf, timeout| {
            reads.push(long);
            if !long { assert_eq!(timeout, 0); return Ok(0); }
            assert!((1..=5).contains(&timeout));
            buf[..8].copy_from_slice(&[0x11, 0xff, 13, 0x2b, 0, 1, 1, 58]);
            Ok(20)
        }).unwrap().unwrap();
        assert_eq!(reads, [false, true]);
        assert!(request.matches(&message));
        let Message::Reply { data, .. } = message else { panic!("not a reply") };
        assert_eq!(crate::microphone::protocol::value(&data, 1), Ok(58));
    }

    #[test]
    fn split_transport_polls_short_again_after_long_has_no_reply() {
        let mut reads = Vec::new();
        let message = read_reports(Duration::from_millis(50), true, |long, buf, _| {
            reads.push(long);
            if reads.len() < 3 { return Ok(0); }
            assert!(!long);
            buf[..7].copy_from_slice(&[0x10, 0xff, 0, 0x1b, 4, 2, 0x5a]);
            Ok(7)
        }).unwrap().unwrap();
        assert_eq!(reads, [false, true, false]);
        assert!(Request::new(DIRECT, 0, 1, &[0, 0, 0x5a]).with_sw_id(11).matches(&message));
    }

    #[test]
    fn single_collection_preserves_blocking_read_and_reports_disconnects() {
        let mut reads = 0;
        assert!(read_reports(Duration::from_millis(50), false, |long, _, timeout| {
            assert!(!long); assert!(timeout > 0); reads += 1; Ok(0)
        }).unwrap().is_none());
        assert_eq!(reads, 1);
        assert!(read_reports(Duration::ZERO, false, |long, _, timeout| {
            assert!(!long); assert_eq!(timeout, 1); reads += 1; Ok(0)
        }).unwrap().is_none());
        assert_eq!(reads, 2);
        assert_eq!(read_reports(Duration::from_millis(50), true, |long, _, _| {
            if long { Err("disconnected".into()) } else { Ok(0) }
        }), Err("disconnected".into()));
    }
}
