//! G915: capability-based HID++ discovery and a separate mapping engine.
//! Ordinary keyboard input stays on the OS HID path. Only G/M keys are diverted,
//! and only after the user enables them. No onboard flash sectors are written.
use std::sync::{Arc, atomic::{AtomicBool, Ordering}, mpsc::{self, Receiver}};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use g13_core::G13Key;
use hidapi::HidApi;
use logi_hidpp::{DIRECT, features as f};
use serde::{Deserialize, Serialize};

use crate::{device::DeviceEvent, engine::Engine, mouse::Link, platform::InputInjector, profiles::{self, FileDto}};

pub mod lighting;
pub mod banks;

const GKEYS: u16 = 0x8010;
const MKEYS: u16 = 0x8020;
const BRIGHTNESS: u16 = 0x8040;
const BATTERY_VOLTAGE: u16 = 0x1001;
pub(crate) const G915_USB: u16 = 0xc33e;
const G915_RECEIVER: u16 = 0xc541;
const KEYS: [G13Key; 5] = [G13Key::G1, G13Key::G2, G13Key::G3, G13Key::G4, G13Key::G5];

/// Ignore bits for keys this model does not have; always release before pressing.
fn gkey_edges(previous: u8, next: u8) -> Vec<(G13Key, bool)> {
    let mut edges = Vec::new();
    for pressed in [false, true] {
        for (bit, key) in KEYS.into_iter().enumerate() {
            if (previous ^ next) & (1 << bit) != 0 && (next & (1 << bit) != 0) == pressed {
                edges.push((key, pressed));
            }
        }
    }
    edges
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeyboardSettings {
    #[serde(default = "banks::default_bank")]
    pub active_bank: String,
    #[serde(default)]
    pub banks: std::collections::BTreeMap<String, banks::BankSettings>,
    #[serde(default)]
    pub enabled: bool,
    /// None leaves the keyboard's lighting alone.
    pub color: Option<String>,
    /// None leaves the current brightness alone; otherwise percent 0..100.
    pub brightness: Option<u8>,
    pub profile: FileDto,
    #[serde(default)]
    pub regular_enabled: bool,
    #[serde(default)]
    pub regular_keys: std::collections::BTreeMap<String, crate::profiles::format::ActionDto>,
    #[serde(default)]
    pub per_key_enabled: bool,
    #[serde(default)]
    pub key_colors: std::collections::BTreeMap<String, String>,
}

impl Default for KeyboardSettings {
    fn default() -> Self {
        Self { active_bank: banks::default_bank(), banks: Default::default(), enabled: false, color: None, brightness: None,
            profile: FileDto { name: "G915".into(), ..FileDto::default() }, regular_enabled: false, regular_keys: Default::default(),
            per_key_enabled: false, key_colors: Default::default() }
    }
}

impl KeyboardSettings {
    pub fn validate(&self) -> Result<(), String> {
        banks::key(&self.active_bank)?;
        if self.banks.keys().any(|b| !banks::NAMES.contains(&b.as_str())) {
            return Err("G915 profiles must use M1, M2 or M3".into());
        }
        self.validate_active()?;
        for bank in banks::NAMES { self.for_bank(bank).validate_active()?; }
        Ok(())
    }

    fn validate_active(&self) -> Result<(), String> {
        if self.brightness.is_some_and(|v| v > 100) { return Err("Brightness must be between 0 and 100".into()); }
        if let Some(c) = &self.color { crate::mouse::settings::parse_color(c)?; }
        for bank in [&self.profile.banks.m1, &self.profile.banks.m2, &self.profile.banks.m3] {
            if bank.keys.keys().any(|k| !["G1", "G2", "G3", "G4", "G5"].contains(&k.as_str())) {
                return Err("G915 bindings must use G1 through G5".into());
            }
        }
        if self.profile.stick.is_some() { return Err("G915 has no stick".into()); }
        profiles::from_dto(self.profile.clone()).map_err(|e| e.to_string())?;
        crate::remap::compile(&self.regular_keys, &self.profile.macros)?;
        lighting::validate(self)?;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct KeyboardStatus {
    pub app_profile: String,
    pub connected: bool,
    pub reconnecting: bool,
    pub name: String,
    pub transport: String,
    pub product_id: u16,
    pub voltage_mv: Option<u16>,
    pub brightness_supported: bool,
    pub lighting_supported: bool,
    pub gkeys_supported: bool,
    pub bank: String,
    pub held: u8,
    pub settings: KeyboardSettings,
    pub message: Option<String>,
    pub error: bool,
    pub revision: u64,
    pub regular_supported: bool,
    pub regular_active: bool,
    pub per_key_supported: bool,
    pub color_keys: Vec<String>,
}

pub enum KeyboardCommand { Apply(String, Box<KeyboardSettings>), SwitchBank(String, String), PauseRegular }

#[derive(Clone, Copy, PartialEq, Eq)]
enum Activation { Configure, SwitchBank }

struct Keyboard {
    link: Link,
    path: std::ffi::CString,
    bridge: lighting::Bridge,
    replace_handle: bool,
    status: KeyboardStatus,
    gkeys: Option<u8>,
    mkeys: Option<u8>,
    rgb: Option<u8>,
    brightness: Option<u8>,
    battery: Option<u8>,
    onboard: Option<u8>,
    original_mode: Option<u8>,
    claimed: bool,
    diverted: bool,
    m_held: u8,
    per_key: Option<u8>,
    leds: Vec<u8>,
    wireless: Option<u8>,
}

fn candidates(api: &HidApi) -> Vec<&hidapi::DeviceInfo> {
    let mut devices: Vec<_> = api.device_list().filter(|d|
        d.vendor_id() == 0x046D && d.usage_page() == 0xFF00 && d.usage() == 2).collect();
    devices.sort_by_key(|d| match d.product_id() {
        G915_USB => 0, G915_RECEIVER => 1, _ => 2,
    });
    devices
}

fn probe_indices(pid: u16) -> &'static [u8] {
    match pid {
        G915_USB => &[DIRECT],
        G915_RECEIVER => &[1, DIRECT, 2, 3, 4, 5, 6],
        _ => &[DIRECT, 1, 2, 3, 4, 5, 6],
    }
}

fn find(api: &HidApi) -> Option<Keyboard> {
    for info in candidates(api) {
        let known = matches!(info.product_id(), G915_USB | G915_RECEIVER);
        let Ok(mut dev) = info.open_device(api) else { continue };
        for &index in probe_indices(info.product_id()) {
            let mut link = Link { dev, long_report: None, index, timeout: Duration::from_millis(if known {400} else {120}),
                sw_id: 0x0C, events: Default::default() };
            let ping = link.call(0, 1, &[0, 0, 0x5A]);
            if ping.as_ref().is_err_and(|e| io_failed(e)) {
                // Do not reuse a handle with an outstanding overlapped write.
                break;
            }
            if ping.is_ok_and(|d| d[0] >= 2 && d[2] == 0x5A) {
                link.timeout = Duration::from_millis(400);
                if let Some(name) = link.name().filter(|n| n.starts_with("G915 ") && !n.contains("TKL") && !n.starts_with("G915 X")) {
                    // An interrupted feature query is not a negative capability
                    // reply. Retry discovery with a fresh handle in that case.
                    let capabilities = (|| -> Result<_, String> {
                        let feature = |id: u16| link.call(0, 0, &id.to_be_bytes())
                            .map(|data| f::root_get_feature(&data).map(|r| r.index));
                        let per_key = feature(f::per_led::FEATURE)?;
                        let leds = per_key.map(|i| lighting::discover_leds(&link, i))
                            .transpose()?.unwrap_or_default();
                        if per_key.is_some() && leds.is_empty() {
                            return Err("Empty G915 LED map".into());
                        }
                        Ok((feature(GKEYS)?, feature(MKEYS)?, feature(f::RGB_EFFECTS)?,
                            feature(BRIGHTNESS)?, feature(BATTERY_VOLTAGE)?,
                            feature(f::ONBOARD_PROFILES)?, per_key, leds, feature(0x1D4B)?))
                    })();
                    let (gkeys,mkeys,rgb,brightness,battery,onboard,per_key,leds,wireless) = match capabilities {
                        Ok(c) => c,
                        Err(e) => { log::warn!("G915 discovery interrupted: {e}"); break; }
                    };
                    let color_keys = lighting::available_keys(&leds);
                    let transport = if matches!(info.bus_type(), hidapi::BusType::Bluetooth) { "Bluetooth" }
                        else if index == DIRECT { "USB" } else { "LIGHTSPEED" };
                    return Some(Keyboard { link, path: info.path().to_owned(), bridge: Default::default(), replace_handle: false,
                        status: KeyboardStatus { connected: true, name, transport: transport.into(),
                        product_id: info.product_id(), gkeys_supported: gkeys.is_some(), lighting_supported: rgb.is_some(),
                        brightness_supported: brightness.is_some(), regular_supported: cfg!(windows), bank: "M1".into(),
                        per_key_supported: rgb.is_some() && per_key.is_some() && !leds.is_empty(), color_keys, ..Default::default() },
                        gkeys, mkeys, rgb, brightness, battery, onboard, original_mode: None, claimed: false, diverted: false, m_held: 0, per_key, leds, wireless });
                }
            }
            dev = link.dev;
        }
    }
    None
}

fn io_failed(error: &str) -> bool {
    error.starts_with("Write failed") || error.starts_with("Read failed")
}

fn transient(error: &str) -> bool {
    io_failed(error) || error == "No response" || error.contains("Busy")
}

fn lost_link(misses: &mut u8, healthy: bool) -> bool {
    *misses = if healthy { 0 } else { misses.saturating_add(1) };
    *misses >= 3
}

impl Keyboard {
    // Replace the failing HID++ collection only. The keyboard, diverted
    // G/M keys, mappings and original onboard mode stay in the same session.
    fn reopen(&mut self, api: &HidApi) -> Result<(), String> {
        self.bridge.invalidate();
        let dev = api.open_path(&self.path).map_err(|e| e.to_string())?;
        self.link.dev = dev;
        self.replace_handle = false;
        // A release can fall between handles. End any existing G-key
        // holds after queued reports, preserving the active bank and maps.
        if self.diverted && let Some(i) = self.gkeys {
            self.link.events.borrow_mut().push_back((i, 0, [0; 16]));
        }
        self.m_held = 0;
        Ok(())
    }

    fn release(&mut self) {
        self.bridge.invalidate();
        self.m_held = 0;
        self.status.held = 0;
        if self.diverted {
            if let Some(i) = self.gkeys { let _ = self.link.call(i, 2, &[0]); }
            self.diverted = false;
        }
        if self.claimed {
            if let Some(i) = self.rgb { let _ = self.link.call(i, 5, &f::rgb::SW_CONTROL_RELEASE); }
            self.claimed = false;
        }
        if let (Some(i), Some(mode)) = (self.onboard, self.original_mode.take()) {
            let _ = self.link.call(i, 1, &[mode]);
        }
    }

    fn set_bank_indicator(&self, bank: &str) -> Result<(), String> {
        if let Some(mkeys) = self.mkeys {
            let bit = banks::NAMES.iter().position(|b| *b == bank).ok_or("Unknown G915 profile")?;
            self.link.call(mkeys, 1, &[1 << bit])?;
        }
        Ok(())
    }

    fn apply(&mut self, settings: &KeyboardSettings, activation: Activation) -> Result<(), String> {
        settings.validate()?;
        if (settings.controls_banks() || settings.brightness.is_some())
            && crate::mouse::worker::GhubWatch::new().running() {
            return Err("Close G HUB before applying G915 settings".into());
        }
        if settings.enabled && self.gkeys.is_none() { return Err("G-key control is unavailable on this connection".into()); }
        if settings.color.is_some() && self.rgb.is_none() { return Err("Lighting control is unavailable on this connection".into()); }
        if settings.brightness.is_some() && self.brightness.is_none() { return Err("Brightness control is unavailable on this connection".into()); }
        if settings.per_key_enabled && (self.per_key.is_none() || self.leds.is_empty()) {
            return Err("Per-key lighting is unavailable on this connection".into());
        }
        // Validate every requested LED before taking control or changing any lights.
        if activation == Activation::SwitchBank && self.diverted {
            // Keep the keyboard reporting G/M transitions throughout the switch.
            // Link queues input in order during HID++ calls, including a lighting frame.
            let previous = self.status.settings.for_bank(&self.status.bank);
            self.set_bank_indicator(&settings.active_bank)?;
            if previous.color != settings.color || previous.brightness != settings.brightness
                || previous.per_key_enabled != settings.per_key_enabled || previous.key_colors != settings.key_colors {
                let result = self.restore_lighting(settings);
                self.lighting_result(result)?;
            }
            return Ok(());
        }
        let frame = settings.color.as_ref().map(|color| lighting::frame(&self.leds, color,
            if settings.per_key_enabled { Some(&settings.key_colors) } else { None })).transpose()?;
        self.release();
        if settings.controls_banks() && let Some(i) = self.onboard {
            let mode = self.link.call(i, 2, &[])?[0];
            if ![1, 2].contains(&mode) { return Err("Unknown onboard profile mode".into()); }
            self.original_mode = Some(mode);
            self.link.call(i, 1, &[2])?;
        }
        // Drop G-key samples from the old input session before re-enabling it.
        // M-key and wake reports received during configuration still need delivery.
        if let Some(gkeys) = self.gkeys {
            self.link.events.borrow_mut().retain(|(feature, _, _)| *feature != gkeys);
        }
        if settings.controls_banks() && let Some(i) = self.gkeys {
            self.diverted = true;
            self.link.call(i, 2, &[1])?;
            self.set_bank_indicator(&settings.active_bank)?;
        }
        let result = self.apply_lighting(settings, frame.as_deref());
        self.lighting_result(result)
    }
    fn lighting_result(&mut self, result: Result<(), String>) -> Result<(), String> {
        if let Err(error) = &result && transient(error) {
            // A transient LED failure must not undo working G/M assignments.
            log::warn!("G915 saved lighting delayed: {error}");
            self.replace_handle |= io_failed(error);
            self.bridge.retry_saved(Instant::now());
            crate::lighting::hub().report(crate::lighting::Device::G915, &result);
            return Ok(());
        }
        result
    }
    fn apply_lighting(&mut self, settings: &KeyboardSettings, frame: Option<&[(u8, [u8; 3])]>) -> Result<(), String> {
        self.bridge.invalidate();
        if let (Some(i), Some(color)) = (self.rgb, &settings.color) {
            let color = crate::mouse::settings::parse_color(color)?;
            // Discover zone/effect indices, rather than assuming mouse layouts.
            let zones = self.link.call(i, 0, &[0xFF, 0xFF, 0])?[2];
            let mut effects = Vec::new();
            for zone in 0..zones {
                let count = self.link.call(i, 0, &[zone, 0xFF, 0])?[4];
                let mut found = None;
                for effect in 0..count {
                    let d = self.link.call(i, 0, &[zone, effect, 0])?;
                    if u16::from_be_bytes([d[2], d[3]]) == f::rgb::EFFECT_STATIC { found = Some(effect); break; }
                }
                effects.push((zone, found.ok_or("Static lighting is unavailable")?));
            }
            if effects.is_empty() { return Err("No lighting zones reported".into()); }
            self.claimed = true;
            self.link.call(i, 5, &[1, 3, 5])?;
            for (zone, effect) in effects {
                self.link.call(i, 1, &f::rgb::cluster_effect(zone, effect, &f::rgb::LiveEffect::Static(color)))?;
            }
            // A complete frame also clears stale per-key colors when returning
            // to one base color. Commit only after every write succeeded.
            if let (Some(per_key), Some(frame)) = (self.per_key, frame)
                && !frame.is_empty() {
                lighting::write_frame(&self.link, per_key, frame)?;
                // Replay the first frame after a software-control claim: the
                // firmware may still be leaving onboard mode during the first send.
                lighting::write_frame(&self.link, per_key, frame)?;
            }
        }
        if let (Some(i), Some(percent)) = (self.brightness, settings.brightness) {
            let info = self.link.call(i, 0, &[])?;
            let max = u16::from_be_bytes([info[0], info[1]]);
            let value = (u32::from(max) * u32::from(percent) / 100) as u16;
            if info[3] & 4 != 0 { self.link.call(i, 4, &[u8::from(percent != 0)])?; }
            if percent != 0 || info[3] & 4 == 0 { self.link.call(i, 2, &value.to_be_bytes())?; }
        }
        Ok(())
    }
    fn bridge_frame(&mut self, frame: &crate::lighting::Frame) -> Result<(), String> {
        let rgb = self.rgb.ok_or("G915 RGB control unavailable")?;
        let per_key = self.per_key.ok_or("G915 per-key RGB unavailable")?;
        let full = !self.claimed || self.bridge.full_due(Instant::now());
        if !self.claimed || self.bridge.failures > 0 {
            // Enter the same static/software mode as normal per-key lighting.
            self.apply_lighting(&KeyboardSettings { color: Some("#000000".into()), ..Default::default() }, None)?;
        } else if full {
            // The G915 may silently return to onboard lighting during idle.
            self.link.call(rgb, 5, &[1, 3, 5])?;
        }
        let colors: Vec<_> = self.leds.iter().map(|id| (*id, frame.colors.get(id).copied().unwrap_or([0; 3]))).collect();
        let changes = self.bridge.changes(&colors, full);
        if !changes.is_empty() {
            lighting::write_frame(&self.link, per_key, &changes)?;
            self.bridge.committed(colors, full, Instant::now());
        }
        Ok(())
    }
    fn restore_lighting(&mut self, settings: &KeyboardSettings) -> Result<(), String> {
        if settings.color.is_none() && self.claimed {
            if let Some(rgb) = self.rgb { self.link.call(rgb, 5, &f::rgb::SW_CONTROL_RELEASE)?; }
            self.claimed = false;
        }
        let frame = settings.color.as_ref().map(|c| lighting::frame(&self.leds, c,
            if settings.per_key_enabled { Some(&settings.key_colors) } else { None })).transpose()?;
        self.apply_lighting(settings, frame.as_deref())
    }

    fn drive_bridge(&mut self, settings: &KeyboardSettings) {
        let hub = crate::lighting::hub();
        let device = crate::lighting::Device::G915;
        let next = hub.frame(device);
        let switching = self.bridge.streaming() != next.is_some();
        if !self.bridge.begin(next.is_some(), Instant::now()) { return; }
        let result = match next {
            Some(frame) => self.bridge_frame(&frame),
            None => self.restore_lighting(&settings.for_bank(&settings.active_bank)),
        };
        let previous = self.bridge.failures;
        self.bridge.finish(result.is_ok(), Instant::now());
        hub.report(device, &result);
        match result {
            Err(error) => {
                if previous == 0 || self.bridge.failures.is_multiple_of(8) {
                    log::warn!("G915 lighting interrupted, retrying: {error}");
                }
                self.replace_handle |= io_failed(&error) || self.bridge.failures == 3;
            }
            Ok(()) if previous > 0 => log::info!("G915 lighting recovered after {previous} failures"),
            Ok(()) if switching => log::info!("G915 lighting source: {}",
                if self.bridge.streaming() { "SignalRGB" } else { "saved colors" }),
            _ => {}
        }
    }

}

/// Read-only hardware check using the same discovery code as the app.
pub fn probe() -> Result<KeyboardStatus, String> {
    let api = HidApi::new().map_err(|e| e.to_string())?;
    let mut keyboard = find(&api).ok_or("No G915 HID++ connection found")?;
    if let Some(i) = keyboard.battery {
        keyboard.status.voltage_mv = keyboard.link.call(i, 0, &[]).ok()
            .map(|d| u16::from_be_bytes([d[0], d[1]]));
    }
    Ok(keyboard.status)
}

pub fn spawn(commands: Receiver<KeyboardCommand>, publish: impl Fn(KeyboardStatus) + Send + 'static,
    shutdown: Arc<AtomicBool>, injector: Arc<dyn InputInjector>, shared: Arc<crate::profiles::shared::Shared>) -> std::io::Result<JoinHandle<()>> {
    thread::Builder::new().name("g915".into()).spawn(move || {
        let mut bank_generation=shared.target().generation;
        let mut last_banks = std::collections::BTreeMap::<String,String>::new();
        let mut remapper = crate::remap::Service::new(injector.clone());
        let mut api = match crate::platform::HidInventory::new() { Ok(a) => a, Err(e) => {
            publish(KeyboardStatus { error: true, message: Some(e.to_string()), ..Default::default() }); return;
        }};
        let mut waiting = false;
        while !shutdown.load(Ordering::Relaxed) {
            let mut target=shared.target();
            if target.generation!=bank_generation {
                last_banks.clear();
                bank_generation=target.generation;
            }
            let mut settings=shared.devices(&target.id).keyboard;
            if let Some(bank)=last_banks.get(&target.id){settings.active_bank=bank.clone();}
            if let Err(e) = api.refresh_devices() { log::warn!("G915 device list: {e}"); }
            if let Some(mut keyboard) = find(&api) {
                log::info!("G915 connected via {}, {} LEDs", keyboard.status.transport, keyboard.leds.len());
                waiting = false;
                let (tx, rx) = mpsc::channel();
                let mut engine = Engine::new(injector.clone(), tx, profiles::from_dto(settings.profile.clone()).unwrap().profile);
                engine.handle(DeviceEvent::Connected);
                if let Err(error) = activate(&mut keyboard, &mut engine, &mut remapper, &settings, Activation::Configure) {
                    log::warn!("G915 initial configuration: {error}");
                    keyboard.release();
                    let _ = remapper.configure(Default::default());
                    keyboard.status.error = true;
                    keyboard.status.message = Some(error);
                }
                keyboard.status.app_profile=target.id.clone();
                keyboard.status.settings = settings.clone();
                keyboard.status.regular_active = remapper.is_active();
                publish(keyboard.status.clone());
                let mut ghub = crate::mouse::worker::GhubWatch::new().running();
                let mut bridge_at = Instant::now();
                let mut misses = 0;
                let mut health = Instant::now();
                let mut reconfigured = Instant::now() - Duration::from_secs(2);
                while !shutdown.load(Ordering::Relaxed) {
                    if keyboard.replace_handle && keyboard.reopen(&api).is_err() { break; }
                    let active=shared.target();
                    if active.id!=target.id || active.generation!=target.generation {
                        if active.generation!=bank_generation {
                            last_banks.clear();
                            bank_generation=active.generation;
                        } else {
                            last_banks.insert(target.id.clone(),settings.active_bank.clone());
                        }
                        target=active;
                        settings=shared.devices(&target.id).keyboard;
                        if let Some(bank)=last_banks.get(&target.id){settings.active_bank=bank.clone();}
                        let result=activate(&mut keyboard,&mut engine,&mut remapper,&settings,Activation::Configure);
                        if result.is_err(){keyboard.release();let _=remapper.configure(Default::default());}
                        keyboard.status.error=result.is_err();
                        keyboard.status.message=result.err();
                        keyboard.status.settings=settings.clone();
                        keyboard.status.app_profile=target.id.clone();
                        keyboard.status.regular_active=remapper.is_active();
                        publish(keyboard.status.clone());
                    }
                    while let Ok(command) = commands.try_recv() {
                        if let KeyboardCommand::Apply(scope,_) | KeyboardCommand::SwitchBank(scope,_) = &command
                            && (*scope!=target.id || *scope!=shared.target().id) {
                            let mut rejected=keyboard.status.clone();
                            rejected.error=true;
                            rejected.message=Some("Return to the app profile you were editing before saving.".into());
                            keyboard.status.revision+=1;rejected.revision=keyboard.status.revision;
                            publish(rejected);
                            continue;
                        }
                        let (next, activation) = match command {
                            KeyboardCommand::Apply(_,next) => (next, Activation::Configure),
                            KeyboardCommand::SwitchBank(_,bank) => {
                                let mut next = settings.clone();
                                next.active_bank = bank;
                                (Box::new(next), Activation::SwitchBank)
                            }
                            KeyboardCommand::PauseRegular => {
                                let result = remapper.configure(Default::default());
                                keyboard.status.regular_active = remapper.is_active();
                                keyboard.status.error = result.is_err();
                                keyboard.status.message = Some(result.err().unwrap_or_else(|| "Regular-key assignments paused. Apply to resume.".into()));
                                publish(keyboard.status.clone());
                                continue;
                            }
                        };
                        let result = activate(&mut keyboard, &mut engine, &mut remapper, &next, activation).and_then(|()| {
                            shared.save_device(&target.id,|devices|devices.keyboard=(*next).clone())
                        });
                        if let Err(e) = result {
                            engine.handle(DeviceEvent::Disconnected);
                            keyboard.release();
                            let _ = remapper.configure(Default::default());
                            keyboard.status.error = true;
                            keyboard.status.message = Some(e);
                        } else {
                            settings = *next;
                            last_banks.insert(target.id.clone(),settings.active_bank.clone());
                            keyboard.status.settings = settings.clone();
                            keyboard.status.error = false;
                            keyboard.status.message = Some("G915 settings saved".into());
                        }
                        keyboard.status.regular_active = remapper.is_active();
                        keyboard.status.revision += 1;
                        publish(keyboard.status.clone());
                    }
                    if let Some((feature, function, data)) = keyboard.link.event(Duration::from_millis(10)) {
                        if Some(feature) == keyboard.wireless && lighting::reconfigure_requested(function, &data)
                            && reconfigured.elapsed() >= Duration::from_secs(2) {
                            reconfigured = Instant::now();
                            engine.handle(DeviceEvent::Disconnected);
                            let _ = remapper.configure(Default::default());
                            let result = activate(&mut keyboard, &mut engine, &mut remapper, &settings, Activation::Configure);
                            keyboard.status.error = result.is_err();
                            keyboard.status.message = result.err();
                            if !keyboard.status.error { engine.handle(DeviceEvent::Connected); }
                            else { keyboard.release(); let _ = remapper.configure(Default::default()); }
                            keyboard.status.held = 0;
                            keyboard.status.regular_active = remapper.is_active();
                            publish(keyboard.status.clone());
                        } else if keyboard.diverted && !keyboard.status.error && function == 0 {
                            if Some(feature) == keyboard.gkeys && settings.enabled {
                                let mask = data[0] & 0x1F;
                                for (key, pressed) in gkey_edges(keyboard.status.held, mask) {
                                    if pressed { crate::lighting::hub().activity(); }
                                    engine.handle(DeviceEvent::Key { key, pressed });
                                }
                                keyboard.status.held = mask;
                            } else if Some(feature) == keyboard.mkeys
                                && let Some(bank) = banks::pressed_bank(&mut keyboard.m_held, data[0])
                                && bank != settings.active_bank {
                                crate::lighting::hub().activity();
                                let mut next = settings.clone();
                                next.active_bank = bank.into();
                                match activate(&mut keyboard, &mut engine, &mut remapper, &next, Activation::SwitchBank) {
                                    Ok(()) => {
                                        settings = next;
                                        last_banks.insert(target.id.clone(),settings.active_bank.clone());
                                        keyboard.status.settings = settings.clone();
                                        keyboard.status.message = Some(format!("G915 profile {bank} active"));
                                        log::info!("G915 physical profile switch to {bank}");
                                    }
                                    Err(error) => {
                                        log::warn!("G915 physical profile switch to {bank} failed: {error}");
                                        // A lost transport or a repeatedly busy keyboard may still
                                        // answer health pings. Reacquire it instead of leaving M keys
                                        // disabled until the user manually saves the configuration.
                                        let reconnect = transient(&error);
                                        keyboard.release();
                                        let _ = remapper.configure(Default::default());
                                        keyboard.status.error = true;
                                        keyboard.status.message = Some(error);
                                        if reconnect {
                                            keyboard.status.regular_active = remapper.is_active();
                                            publish(keyboard.status.clone());
                                            break;
                                        }
                                    }
                                }
                                keyboard.status.regular_active = remapper.is_active();
                            }
                            keyboard.status.bank = engine.active_bank_name().into();
                            publish(keyboard.status.clone());
                        }
                    }
                    if !ghub && !keyboard.replace_handle && bridge_at.elapsed() >= Duration::from_millis(50) {
                        bridge_at = Instant::now();
                        keyboard.drive_bridge(&settings);
                    }
                    engine.tick();
                    // Device output is G13-specific; never send it to this keyboard.
                    while rx.try_recv().is_ok() {}
                    if !keyboard.replace_handle && health.elapsed() >= Duration::from_secs(2) {
                        ghub = crate::mouse::worker::GhubWatch::new().running();
                        if (keyboard.diverted || keyboard.claimed || remapper.is_active()) && ghub {
                            engine.handle(DeviceEvent::Disconnected);
                            keyboard.release();
                            let _ = remapper.configure(Default::default());
                            keyboard.status.held = 0;
                            keyboard.status.error = true;
                            keyboard.status.message = Some("G HUB started. Close it, then apply your G915 settings again.".into());
                        }
                        let ping = keyboard.link.call(0, 1, &[0, 0, 0x5A]);
                        let healthy = ping.as_ref().is_ok_and(|r| r[0] >= 2 && r[2] == 0x5a);
                        if lost_link(&mut misses, healthy) {
                            log::warn!("G915 missed three health checks, rediscovering");
                            break;
                        }
                        if !healthy {
                            log::warn!("G915 health check {misses}/3 failed: {:?}", ping.err());
                            health = Instant::now();
                            // No more reports can arrive for a removed device.
                            // Do not hold synthetic outputs through discovery.
                            if keyboard.reopen(&api).is_err() { break; }
                            continue;
                        }
                        if keyboard.status.error && keyboard.status.message.as_deref().is_some_and(transient) {
                            log::info!("G915 responded after a configuration failure, retrying setup");
                            break;
                        }
                        if let Some(i) = keyboard.battery {
                            match keyboard.link.call(i, 0, &[]) {
                                Ok(d) => keyboard.status.voltage_mv = Some(u16::from_be_bytes([d[0], d[1]])),
                                Err(e) if io_failed(&e) => { let _ = keyboard.reopen(&api); }
                                Err(_) => {}
                            }
                        }
                        keyboard.status.regular_active = remapper.is_active();
                        publish(keyboard.status.clone());
                        health = Instant::now();
                    }
                }
                engine.shutdown();
                let _ = remapper.configure(Default::default());
                keyboard.release();
                crate::lighting::hub().report(crate::lighting::Device::G915, &Ok(()));
                if shutdown.load(Ordering::Relaxed) { return; }
                let _ = api.refresh_devices();
            }
            // A receiver alone is not a keyboard. Only the dedicated wired
            // product is positive evidence while HID++ is temporarily silent.
            let wired = api.device_list().any(|d| d.vendor_id() == 0x046D && d.product_id() == G915_USB);
            if wired && !waiting { log::warn!("G915 present on USB, waiting for HID++"); }
            waiting = wired;
            publish(KeyboardStatus {
                app_profile:target.id.clone(), settings: settings.clone(), connected: wired,
                reconnecting: wired, error: wired,
                message: wired.then(|| "G915 detected on USB. Retrying the control connection.".into()),
                ..Default::default()
            });
            // Discard stale changes queued before disconnect; they must be explicitly retried.
            while commands.try_recv().is_ok() {}
            for _ in 0..30 {
                if shutdown.load(Ordering::Relaxed) { return; }
                thread::sleep(Duration::from_millis(100));
            }
        }
    })
}

// All bank changes release held outputs and stop macro players before replacing
// either map. A failure leaves input unmapped, never a partially active profile.
fn activate(keyboard: &mut Keyboard, engine: &mut Engine, remapper: &mut crate::remap::Service,
    settings: &KeyboardSettings, activation: Activation) -> Result<(), String> {
    settings.validate()?;
    engine.handle(DeviceEvent::Disconnected);
    remapper.configure(Default::default())?;
    // A G-key held across a live bank switch must be released before it
    // can trigger its new assignment. Its output was released above.
    if activation == Activation::Configure || !keyboard.diverted { keyboard.status.held = 0; }
    let effective = settings.for_bank(&settings.active_bank);
    keyboard.apply(&effective, activation)?;
    apply_regular(remapper, &effective)?;
    engine.set_profile(profiles::from_dto(settings.profile.clone()).map_err(|e| e.to_string())?.profile);
    engine.handle(DeviceEvent::Connected);
    let key = banks::key(&settings.active_bank)?;
    engine.handle(DeviceEvent::Key { key, pressed: true });
    engine.handle(DeviceEvent::Key { key, pressed: false });
    keyboard.status.bank = engine.active_bank_name().into();
    Ok(())
}

fn apply_regular(remapper: &mut crate::remap::Service, settings: &KeyboardSettings) -> Result<(), String> {
    let assignments = if settings.regular_enabled {
        crate::remap::compile(&settings.regular_keys, &settings.profile.macros)?
    } else { Default::default() };
    remapper.configure(assignments)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_bad_write_or_ping_does_not_drop_a_keyboard_session() {
        assert!(io_failed("Write failed: hidapi error: hid_write/WaitForSingleObject"));
        assert!(transient("HID++ error: Busy"));
        assert!(!transient("Unknown G915 profile"));
        assert_eq!(probe_indices(G915_USB), [DIRECT]);
        assert_eq!(probe_indices(G915_RECEIVER)[0], 1);
        let mut misses = 0;
        for ok in [false, true, false, false, true, false, false] {
            assert!(!lost_link(&mut misses, ok));
        }
        assert!(lost_link(&mut misses, false));
    }
    #[test]
    fn simultaneous_gkey_changes_release_first_and_ignore_other_bits() {
        assert_eq!(gkey_edges(0b00010, 0b11100001), vec![(G13Key::G2, false), (G13Key::G1, true)]);
        assert!(gkey_edges(0b11111, 0b11111).is_empty());
    }

    #[test]
    fn g915_disconnect_releases_chords_and_profile_edits_do_not_rebind_held_keys() {
        use crate::{keycode::KeyCode, platform::mock::{Injected, RecordingInjector}};
        let dto: FileDto = serde_json::from_str(r#"{"name":"G915","banks":{"M1":{"G1":"Ctrl+C"},"M2":{"G1":"F5"}}}"#).unwrap();
        let injector = Arc::new(RecordingInjector::new());
        let (tx, _rx) = mpsc::channel();
        let mut engine = Engine::new(injector.clone(), tx, profiles::from_dto(dto).unwrap().profile);
        for (key, pressed) in gkey_edges(0, 1) { engine.handle(DeviceEvent::Key { key, pressed }); }
        injector.take();
        engine.handle(DeviceEvent::Key { key: G13Key::M2, pressed: true });
        for (key, pressed) in gkey_edges(1, 0) { engine.handle(DeviceEvent::Key { key, pressed }); }
        assert_eq!(injector.take(), vec![Injected::Key(KeyCode::C, false), Injected::Key(KeyCode::LeftCtrl, false)]);
        for (key, pressed) in gkey_edges(0, 1) { engine.handle(DeviceEvent::Key { key, pressed }); }
        assert_eq!(injector.take(), vec![Injected::Key(KeyCode::F5, true)]);
        engine.handle(DeviceEvent::Disconnected);
        assert_eq!(injector.take(), vec![Injected::Key(KeyCode::F5, false)]);
    }
    #[test]
    fn reject_invalid_settings_before_device_io() {
        let mut s = KeyboardSettings::default();
        assert!(s.validate().is_ok());
        s.brightness = Some(101);
        assert!(s.validate().is_err());
        s.brightness = None;
        s.color = Some("invalid".into());
        assert!(s.validate().is_err());
        s.color = None;
        s.profile.banks.m1.keys.insert("G6".into(), profiles::format::ActionDto::Chord("A".into()));
        assert!(s.validate().is_err());
    }
}
