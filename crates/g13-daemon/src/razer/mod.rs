//! Single Naga V2 Pro HID owner for lighting and opt-in temporary PC controls.
pub mod config;
mod controls;
mod leds;
pub mod protocol;
mod recovery;
use crate::lighting;
use hidapi::{HidApi, HidDevice};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::Receiver,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

pub const ZONES: [u8; 2] = [4, 5];
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub enabled: bool,
    pub brightness: u8,
    pub colors: BTreeMap<u8, String>,
    pub controls: config::Controls,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            brightness: 100,
            colors: ZONES.map(|id| (id, "#00ff00".into())).into(),
            controls: config::Controls::default(),
        }
    }
}
impl Settings {
    pub fn validate(&self) -> Result<(), String> {
        if self.brightness > 100 {
            return Err("Brightness must be between 0 and 100".into());
        }
        if self.colors.keys().copied().collect::<Vec<_>>() != ZONES {
            return Err("Choose colors for the Naga logo and side panel".into());
        }
        for color in self.colors.values() {
            crate::mouse::settings::parse_color(color)?;
        }
        self.controls.validate()
    }
    fn colors(&self) -> [[u8; 3]; 2] {
        ZONES.map(|id| {
            crate::mouse::settings::parse_color(&self.colors[&id]).expect("validated settings")
        })
    }
}
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Status {
    pub app_profile: String,
    pub connected: bool,
    pub connection: String,
    pub settings: Settings,
    pub lighting_active: bool,
    pub synapse_running: bool,
    pub message: Option<String>,
    pub error: bool,
    pub revision: u64,
    pub controls_active: bool,
    pub active_profile: Option<String>,
    pub dpi: Option<u16>,
    pub side_plate: u8,
    pub controls_error: Option<String>,
    pub controls_revision: u64,
    pub controls_pending: bool,
    pub last_input: Option<String>,
}
pub enum Command {
    Lighting(String, Settings),
}
struct Original {
    effect: protocol::Report,
    brightness: u8,
}
struct Session {
    dev: HidDevice,
    path: std::ffi::CString,
    dpi_inputs: Vec<HidDevice>,
    keys: Option<crate::platform::NagaKeys>,
    pid: u16,
    original: Option<Vec<Original>>,
    applied: leds::Applied,
    controls: controls::Controller,
    journal: recovery::Journal,
    recovered: bool,
    recovery_error: Option<String>,
    health_misses: u8,
    retry_controls: UsbRetry,
    lighting_retry: Option<leds::Retry>,
    next_plate_check: Instant,
}
#[derive(Default)]
struct UsbRetry {
    at: Option<Instant>,
    failures: u8,
}
impl UsbRetry {
    fn failed(&mut self, now: Instant) {
        self.failures = self.failures.saturating_add(1).min(5);
        self.at = Some(now + Duration::from_secs((1 << self.failures).min(30)));
    }
    fn waiting(&self, now: Instant) -> bool {
        self.at.is_some_and(|at| now < at)
    }
}
// A receiver can remain enumerated after its mouse goes away. On wired USB
// enumeration tracks the actual mouse, without sending a recurring command.
fn lost_link(listed: bool, probe: Option<bool>, misses: &mut u8) -> bool {
    if let Some(success) = probe {
        *misses = if success { 0 } else { misses.saturating_add(1) };
    }
    !listed || *misses >= 3
}
impl Session {
    fn read_dpi_notifications(&mut self) {
        let mut latest = None;
        self.dpi_inputs.retain(|input| {
            // Bounded, nonblocking reads keep lighting and button routing on
            // this same owner thread responsive. Only DPI events are decoded.
            for _ in 0..64 {
                let mut data = [0; 64];
                match input.read_timeout(&mut data, 0) {
                    Ok(0) => break,
                    Ok(len) => {
                        if let Some(dpi) = protocol::dpi_notification(&data[..len]) {
                            latest = Some(dpi);
                        }
                    }
                    Err(error) => {
                        log::warn!("Naga DPI notification input lost: {error}");
                        return false;
                    }
                }
            }
            true
        });
        if let Some(dpi) = latest {
            log::debug!("Naga sensor announced DPI: {} x {}", dpi[0], dpi[1]);
            self.controls.observe_dpi(dpi);
        }
    }
    fn call(&self, p: protocol::Report) -> Result<protocol::Report, String> {
        protocol::exchange_delay(&self.dev, p, delay(self.pid))
    }
    fn check_plate(&mut self, controls: &config::Controls) {
        if !controls.enabled || controls.plate != 0 || self.retry_controls.at.is_some()
            || self.controls.sensor_pending()
            || (self.controls.plate != 0 && Instant::now() < self.next_plate_check)
        {
            return;
        }
        let result = self.call(protocol::side_plate());
        let delay = match result {
            Ok(reply) if [1, 3, 4].contains(&reply[9]) => {
                self.controls.plate = reply[9];
                Duration::from_secs(10)
            }
            Err(error) => {
                log::warn!("Naga side plate check failed: {error}");
                Duration::from_secs(30)
            }
            _ => Duration::from_secs(10),
        };
        self.next_plate_check = Instant::now() + delay;
    }
    fn controls_tick(
        &mut self, config: &mut config::Controls, profile_index:usize, blocked:bool,
    ) -> bool {
        if self.retry_controls.waiting(Instant::now()) {
            return false;
        }
        if self.retry_controls.at.take().is_some() {
            self.controls.reconnect(); // preserves an emergency pause
            self.recovery_error = None;
        }
        let changed = self.update_controls(config, profile_index, blocked);
        if self.controls.waiting_for_usb() {
            self.retry_controls.failed(Instant::now());
        } else {
            self.retry_controls = UsbRetry::default();
        }
        changed
    }
    fn update_controls(
        &mut self,
        config: &mut config::Controls,
        profile_index:usize,
        blocked: bool,
    ) -> bool {
        let dev = &self.dev;
        let pause = delay(self.pid);
        let plate = if config.plate == 0 {
            self.controls.plate
        } else {
            config.plate
        };
        if config.enabled && !blocked && self.keys.as_ref().is_none_or(|k| !k.alive())
            && (self.controls.needs_keys() || config::plan(&config.profiles[profile_index], plate)
                .is_ok_and(|plan| !plan.assignments.is_empty()))
        {
            let journal = &mut self.journal;
            let restored = self.controls.release(&mut |p| {
                journal.transact(&mut |r| protocol::exchange_delay(dev, r, pause), p)
            });
            // A stock profile can run natively again once the temporary
            // triggers have been restored. Forget its previous routing plan.
            self.controls.reconnect();
            self.controls.error = Some(restored.err().unwrap_or_else(||
                "Cannot listen to the Naga buttons; reconnect the mouse and save controls".into()
            ));
            self.applied = leds::Applied::default();
            return false;
        }
        if !blocked && !self.recovered {
            if self.recovery_error.is_none() {
                // A recovery mode transition can reset lighting even if a later
                // verification fails. Always resend the selected lighting source.
                self.applied = leds::Applied::default();
                match self
                    .journal
                    .recover(&mut |p| protocol::exchange_delay(dev, p, pause))
                {
                    Ok(changed) => {
                        self.recovered = true;
                        if changed {
                            self.applied = leds::Applied::default();
                        }
                    }
                    Err(e) => {
                        log::warn!("Naga button recovery blocked: {e}");
                        self.recovery_error = Some(e);
                    }
                }
            }
            if let Some(error) = &self.recovery_error {
                self.controls.error = Some(error.clone());
                return false;
            }
        }
        let generation = self.controls.generation;
        let journal = &mut self.journal;
        let changed = self.controls.tick_profile(
            &mut |p| journal.transact(&mut |r| protocol::exchange_delay(dev, r, pause), p),
            config,
            profile_index,
            blocked,
        );
        // Mode changes may reset volatile lighting too. Reapply the current
        // saved/bridge frame after a control transaction or restoration.
        if generation != self.controls.generation {
            self.applied = leds::Applied::default();
        }
        changed
    }
    fn detach(
        mut self,
        injector: Arc<dyn crate::platform::InputInjector>,
        online: bool,
    ) -> (Option<String>, controls::Controller, Option<Vec<Original>>) {
        let dev = &self.dev;
        let pause = delay(self.pid);
        let journal = &mut self.journal;
        if online {
            let _ = self.controls.release(&mut |p| {
                journal.transact(&mut |r| protocol::exchange_delay(dev, r, pause), p)
            });
            let _ = self.release();
        } else if let Err(e) = self.controls.pause_offline() {
            log::warn!("Could not release Naga software actions: {e}");
        }
        // A timeout can happen while mappings survive in the mouse.
        // Carry the original snapshot into rediscovery, never capture our own
        // temporary assignments as the user's originals.
        let mut controls =
            std::mem::replace(&mut self.controls, controls::Controller::new(injector));
        controls.reconnect();
        (self.journal.identity.as_ref().ok().cloned(), controls, self.original.take())
    }
    fn claim(&mut self) -> Result<(), String> {
        if self.original.is_none() {
            let mut snapshot = Vec::new();
            for zone in ZONES {
                let effect = self.call(protocol::effect(0x1f, zone))?;
                protocol::restore_effect(0x1f, &effect)?;
                if effect[10] != zone {
                    return Err("Unexpected Razer lighting zone reply".into());
                }
                let brightness = self.call(protocol::brightness(0x1f, zone))?;
                if brightness[10] != zone {
                    return Err("Unexpected Razer brightness zone reply".into());
                }
                snapshot.push(Original {
                    effect,
                    brightness: brightness[11],
                });
            }
            self.original = Some(snapshot);
        }
        Ok(())
    }
    fn apply(&mut self, colors: [[u8; 3]; 2], brightness: u8, verify: bool) -> Result<(), String> {
        self.claim()?;
        let pause = delay(self.pid);
        self.applied.apply(colors, brightness, verify, |request| {
            protocol::exchange_delay(&self.dev, request, pause)
        })
    }
    fn release(&mut self) -> Result<(), String> {
        self.applied = leds::Applied::default();
        if let Some(original) = &self.original {
            for (zone, saved) in ZONES.into_iter().zip(original) {
                self.call(protocol::restore_effect(0x1f, &saved.effect)?)?;
                self.call(protocol::set_brightness(0x1f, zone, saved.brightness))?;
            }
        }
        self.original = None;
        Ok(())
    }
    fn saved(&mut self, settings: &Settings, verify: bool) -> Result<(), String> {
        if settings.enabled {
            self.apply(settings.colors(), settings.brightness, verify)
        } else {
            self.release()
        }
    }
    fn drive_lighting(&mut self, settings: &Settings, frame: Option<&lighting::Frame>, synapse: bool) -> Result<(), String> {
        if let Some(retry) = &self.lighting_retry
            && Instant::now() < retry.at && !synapse
        {
            return Err(retry.message.clone());
        }
        let result = if synapse {
            self.release().and_then(|()| {
                if settings.enabled || frame.is_some() { Err("Close Razer Synapse to use Naga lighting".into()) } else { Ok(()) }
            })
        } else if let Some(frame) = frame {
            self.apply(frame_colors(settings, frame), settings.brightness, false)
        } else {
            self.saved(settings, false)
        };
        if synapse {
            self.lighting_retry = None;
            return result;
        }
        // A busy or corrupt lighting reply must never reload the live button
        // table. Only the independent connection checks may detach a session.
        match result {
            Err(error) => {
                if self.lighting_retry.is_none() {
                    log::warn!("Naga lighting retry: {error}");
                }
                let retry = leds::Retry::after(self.lighting_retry.as_ref(), Instant::now(), error);
                let message = retry.message.clone();
                self.lighting_retry = Some(retry);
                Err(message)
            }
            Ok(()) => {
                if self.lighting_retry.take().is_some() {
                    log::info!("Naga lighting recovered");
                }
                Ok(())
            }
        }
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        let dev = &self.dev;
        let pause = delay(self.pid);
        let journal = &mut self.journal;
        if let Err(e) = self
            .controls
            .release(&mut |p| journal.transact(&mut |r| protocol::exchange_delay(dev, r, pause), p))
        {
            log::warn!("{e}");
        }
        let _ = self.release();
    }
}
fn delay(pid: u16) -> Duration {
    Duration::from_millis(if pid == protocol::WIRELESS { 31 } else { 15 })
}

fn find(
    api: &HidApi,
    injector: Arc<dyn crate::platform::InputInjector>,
    recovery_path: Option<&Path>,
) -> Option<Session> {
    // Wired first; exactly one transport owns the mouse even when its receiver is plugged in.
    for pid in [protocol::WIRED, protocol::WIRELESS] {
        for info in api.device_list().filter(|i| {
            i.vendor_id() == 0x1532
                && i.product_id() == pid
                && i.interface_number() == 0
                && i.usage_page() == 1
                && i.usage() == 2
        }) {
            let Ok(dev) = info.open_device(api) else {
                continue;
            };
            if protocol::exchange(&dev, protocol::firmware(0x1f)).is_err() {
                continue;
            }
            let identity = protocol::exchange_delay(&dev, protocol::serial(), delay(pid))
                .and_then(|r| protocol::read_serial(&r));
            if identity.as_ref().is_err_and(|e| protocol::usb_timeout(e)) {
                continue;
            }
            return Some(Session {
                path: info.path().to_owned(),
                health_misses: 0,
                retry_controls: UsbRetry::default(),
                lighting_retry: None,
                next_plate_check: Instant::now(),
                dpi_inputs: crate::platform::naga_notifications(api, &dev, pid),
                keys: None, // attached to the selected controller after handoff
                dev,
                pid,
                original: None,
                applied: leds::Applied::default(),
                controls: controls::Controller::new(injector.clone()),
                journal: recovery::Journal::new(recovery_path.map(Path::to_owned), identity),
                recovered: false,
                recovery_error: None,
            });
        }
    }
    None
}
fn synapse_running(system: &mut sysinfo::System) -> bool {
    system.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    system.processes().values().any(|p| {
        matches!(
            p.name().to_string_lossy().to_ascii_lowercase().as_str(),
            "razerappengine.exe"
                | "razer synapse 3.exe"
                | "razersynapse.exe"
                | "razer chroma app.exe"
        )
    })
}
fn frame_colors(settings: &Settings, frame: &lighting::Frame) -> [[u8; 3]; 2] {
    let saved = settings.colors();
    std::array::from_fn(|index| {
        frame
            .colors
            .get(&ZONES[index])
            .copied()
            .unwrap_or(saved[index])
    })
}

pub fn spawn(
    commands: Receiver<Command>,
    publish: impl Fn(Status) + Send + 'static,
    shutdown: Arc<AtomicBool>,
    config: Option<PathBuf>,
    injector: Arc<dyn crate::platform::InputInjector>,
    shared: Arc<crate::profiles::shared::Shared>,
) -> std::io::Result<JoinHandle<()>> {
    thread::Builder::new().name("naga".into()).spawn(move || {
        let recovery_path = config.as_ref().map(|dir|dir.join("naga-button-recovery.json"));
        let mut target=shared.target();
        let snapshot=shared.snapshot();
        let mut settings=Settings {controls:snapshot.controls,..Default::default()};
        shared.devices(&target.id).naga.apply(&mut settings);
        let mut status=Status {controls_revision:snapshot.revision,settings:settings.clone(),app_profile:target.id.clone(),..Default::default()};
        let mut hid=crate::platform::HidInventory::new().ok();
        let mut system = sysinfo::System::new();
        let mut session: Option<Session> = None;
        let mut pending_controls=None;
        let mut wired_present = false;
        let mut health = Instant::now() - Duration::from_secs(3);
        let mut published = Instant::now() - Duration::from_secs(1);
        let mut last_status = None;
        let mut runtime_error = false;
        while !shutdown.load(Ordering::Relaxed) {
            if health.elapsed() >= Duration::from_secs(2) {
                status.synapse_running = synapse_running(&mut system);
                if hid.is_none(){hid=crate::platform::HidInventory::new().ok();}
                if let Some(api)=&mut hid {
                let scanned = api.refresh_devices().is_ok();
                let wired_now = api.device_list().any(|i| i.vendor_id()==0x1532 && i.product_id()==protocol::WIRED);
                if let Some(s) = &mut session {
                    let listed = !scanned || api.device_list().any(|i| i.path()==s.path.as_c_str());
                    let wired_arrived = scanned && !wired_present && wired_now && s.pid == protocol::WIRELESS;
                    // On a listed wired mouse a lighting fault alone must never
                    // decide the lifetime of the button router.
                    let probe = (listed && (s.pid == protocol::WIRELESS || s.retry_controls.at.is_some()))
                        .then(|| s.call(protocol::firmware(0x1f)).is_ok());
                    if probe.is_none() { s.health_misses=0; }
                    if lost_link(listed, probe, &mut s.health_misses) || wired_arrived {
                        pending_controls=session.take().map(|s|s.detach(injector.clone(),wired_arrived && listed));
                    }
                }
                if scanned { wired_present = wired_now; }
                if session.is_none() {
                    session = find(api,injector.clone(),recovery_path.as_deref());
                    if let Some(s)=&mut session && let Some((identity,controls,original))=pending_controls.take()
                        && identity.is_some() && identity.as_ref()==s.journal.identity.as_ref().ok() {
                        s.controls=controls; s.original=original;
                    }
                }
                if let Some(s)=&mut session {
                    if s.health_misses == 0 && !status.synapse_running {
                        s.check_plate(&settings.controls);
                    }
                    if s.keys.as_ref().is_none_or(|k|!k.alive()) {
                        s.keys=None;
                        s.keys=crate::platform::NagaKeys::start(api,&s.dev,s.pid,s.controls.input_handler()).map_err(|e|log::warn!("{e}")).ok();
                    }
                    if s.dpi_inputs.is_empty() {
                        s.dpi_inputs=crate::platform::naga_notifications(api,&s.dev,s.pid);
                    }
                    s.read_dpi_notifications();
                    let dev=&s.dev;let pause=delay(s.pid);
                    if s.health_misses==0 {
                        s.controls.refresh_dpi(&mut |p|protocol::exchange_delay(dev,p,pause));
                    }
                }
                }
                health = Instant::now();
            }
            let active=shared.target();
            let switching = active.id != target.id && active.generation == target.generation;
            if active.id!=target.id || active.generation!=target.generation {
                target=active;
                shared.devices(&target.id).naga.apply(&mut settings);
                status.app_profile=target.id.clone();status.settings=settings.clone();
            }
            if shared.revision()!=status.controls_revision {
                let snapshot=shared.snapshot();
                settings.controls=snapshot.controls;
                status.controls_revision=snapshot.revision;
                status.controls_pending=settings.controls.enabled && session.is_some() && !status.synapse_running;
                status.controls_active=false; status.active_profile=None; status.dpi=None; status.controls_error=None;
                if let Some(s)=&mut session {
                    // Manual selection also increments the catalog revision.
                    // A same-profile save or backup restore forces a fresh check.
                    if !switching { s.controls.retry(); }
                    s.recovery_error=None;s.retry_controls=UsbRetry::default();
                }
                status.settings=settings.clone();
                publish(status.clone());
            }
            status.connected = session.is_some();
            status.connection = session.as_ref().map(|s| if s.pid == protocol::WIRED { "USB" } else { "Wireless receiver" }.into()).unwrap_or_default();
            while let Ok(command) = commands.try_recv() {
                let mut next=match command {
                    Command::Lighting(id,_) if id!=target.id || id!=shared.target().id => {
                        status.error=true;status.revision+=1;status.message=Some("Return to the app profile you were editing before saving.".into());publish(status.clone());continue;
                    }
                    Command::Lighting(_,next)=>next,
                };
                // Lighting-only clients cannot erase the independently edited controls.
                next.controls=settings.controls.clone();
                let result = next.validate().and_then(|()| {
                    if status.synapse_running { return Err("Close Razer Synapse before controlling Naga lighting".into()); }
                    let device = session.as_mut().ok_or("Wake or connect the Naga V2 Pro")?;
                    device.saved(&next, true)?;
                    device.lighting_retry = None;
                    if let Err(error) = shared.save_device(&target.id,|devices|devices.naga=(&next).into()) { let _ = device.saved(&settings, false); return Err(error); }
                    settings = next; status.settings = settings.clone(); Ok(())
                });
                status.revision += 1; status.error = result.is_err();
                status.message = Some(result.err().unwrap_or_else(||"Naga lighting saved".into()));
                publish(status.clone());
            }
            if let Some(s)=&mut session {
                s.read_dpi_notifications();
                if let Some(index)=settings.controls.profiles.iter().position(|p|p.id==target.id)
                    && s.controls_tick(&mut settings.controls,index,status.synapse_running) {
                    if let Err(e)=shared.save_controls(&settings.controls,&BTreeMap::new(),status.controls_revision) {
                        settings.controls=shared.snapshot().controls;
                        s.controls.error=Some(format!("Profile change could not be saved: {e}"));
                    }
                    status.settings=settings.clone();
                }
                s.read_dpi_notifications();
                status.controls_pending=false;
                status.controls_active=s.controls.active();status.active_profile=s.controls.name();status.dpi=s.controls.dpi;
                status.side_plate=s.controls.plate;
                status.controls_error=if s.retry_controls.at.is_some() {
                    Some("The Naga control connection timed out. G Nexus will retry automatically.".into())
                } else if s.controls.sensor_pending() {
                    Some("Naga buttons are active. G Nexus will retry the sensitivity change.".into())
                } else {s.controls.error.clone()};
                status.last_input=s.controls.last_input.clone();
            } else {status.controls_pending=false;status.controls_active=false;status.active_profile=None;status.dpi=None;}
            let frame = lighting::hub().frame(lighting::Device::Razer);
            let result = if let Some(device) = session.as_mut() {
                device.drive_lighting(&settings, frame.as_ref(), status.synapse_running)
            } else if settings.enabled || frame.is_some() { Err("Wake or connect the Naga V2 Pro".into()) }
            else { Ok(()) };
            lighting::hub().report(lighting::Device::Razer, &result);
            if let Err(error) = result {
                runtime_error = true; status.error = true; status.message = Some(error.clone());
            } else if runtime_error {
                runtime_error = false;
                status.error = false; status.message = None;
            }
            status.connected = session.is_some();
            status.lighting_active = session.as_ref().is_some_and(|s|s.original.is_some());
            if !status.connected { status.message = Some("Wake or connect the Naga V2 Pro using USB or its receiver".into()); }
            else if status.synapse_running { status.message = Some("Close Razer Synapse and disable the native Naga devices in SignalRGB to use G Nexus lighting".into()); }
            else if status.message.as_deref().is_some_and(|m| m.starts_with("Close Razer Synapse") || m.starts_with("Wake or connect")) {
                status.message = None;
            }
            if published.elapsed() >= Duration::from_millis(500) && last_status.as_ref() != Some(&status) {
                publish(status.clone()); last_status = Some(status.clone()); published = Instant::now();
            }
            thread::sleep(Duration::from_millis(if status.controls_active {20}else{100}));
        }
        drop(session); // restores captured controls, effects and brightness
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_brief_gap_keeps_the_session_and_actual_removal_releases_it() {
        let mut misses=0;
        assert!(!lost_link(true,None,&mut misses));
        for probe in [false,false,true,false,false] {
            assert!(!lost_link(true,Some(probe),&mut misses));
        }
        assert!(lost_link(true,Some(false),&mut misses));
        assert!(lost_link(false,None,&mut 0));
    }
    #[test]
    fn control_retries_back_off_and_reset_after_recovery() {
        let now=Instant::now();
        let mut retry=UsbRetry::default();
        for seconds in [2,4,8,16,30,30] {
            retry.failed(now);
            assert!(retry.waiting(now + Duration::from_secs(seconds-1)));
            assert!(!retry.waiting(now + Duration::from_secs(seconds)));
        }
        assert!(!UsbRetry::default().waiting(now));
    }
    #[test]
    fn old_lighting_settings_migrate_without_enabling_controls() {
        let s: Settings = serde_json::from_str(
            r##"{"enabled":true,"brightness":100,"colors":{"4":"#00ff00","5":"#00ff00"}}"##,
        )
        .unwrap();
        s.validate().unwrap();
        assert!(s.enabled);
        assert!(!s.controls.enabled);
        assert_eq!(s.colors(), [[0, 255, 0]; 2]);
        let roundtrip: Settings = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
        assert_eq!(s, roundtrip);
    }
    #[test]
    fn settings_reject_unknown_zones_and_invalid_values() {
        let mut s = Settings::default();
        assert!(s.validate().is_ok());
        s.brightness = 101;
        assert!(s.validate().is_err());
        s.brightness = 100;
        s.colors.insert(1, "#ffffff".into());
        assert!(s.validate().is_err());
        s.colors.remove(&1);
        s.colors.insert(4, "not a color".into());
        assert!(s.validate().is_err());
    }
    #[test]
    fn partial_stream_uses_saved_color_for_missing_zone() {
        let s = Settings::default();
        let f = lighting::Frame {
            colors: [(4, [1, 2, 3]), (99, [9, 9, 9])].into(),
            sequence: 1,
        };
        assert_eq!(frame_colors(&s, &f), [[1, 2, 3], [0, 255, 0]]);
    }
}
