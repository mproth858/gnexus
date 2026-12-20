//! Single-pedal PCsensor FS22. Only the configuration collection is opened.
//! Windows delivers the pedal's resulting key/mouse events normally.
pub mod protocol;
use crate::profiles::shared::{Shared, Target};
use hidapi::{HidApi, HidDevice};
pub use protocol::Assignment;
use protocol::{equivalent, read, write_verified};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError, Sender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Status {
    pub connected: bool,
    pub app_profile: String,
    pub assignment: Option<Assignment>,
    pub onboard: Option<String>,
    pub error: Option<String>,
}
pub struct Save {
    pub profile: String,
    pub assignment: Option<Assignment>,
    pub reply: Sender<Result<Status, String>>,
}
#[derive(Clone, Serialize, Deserialize)]
struct Original {
    original: Vec<u8>,
    before: Vec<u8>,
    requested: Vec<u8>,
}
type Entries = BTreeMap<String, Original>;

struct Journal {
    path: Option<PathBuf>,
    entries: Entries,
}
impl Journal {
    fn open(dir: Option<&Path>) -> Result<Self, String> {
        let path = dir.map(|p| p.join("fs22-recovery.json"));
        let entries = match path.as_deref().map(fs::read).transpose() {
            Ok(Some(bytes)) => serde_json::from_slice(&bytes)
                .map_err(|e| format!("Could not read FS22 recovery data: {e}"))?,
            Ok(None) => Entries::new(),
            Err(e) if e.kind() == ErrorKind::NotFound => Entries::new(),
            Err(e) => return Err(e.to_string()),
        };
        Ok(Self { path, entries })
    }
    fn update(&mut self, id: &str, entry: Option<Original>) -> Result<(), String> {
        let path = self
            .path
            .as_ref()
            .ok_or("No directory for FS22 recovery data")?;
        let mut next = self.entries.clone();
        if let Some(e) = entry {
            next.insert(id.into(), e);
        } else {
            next.remove(id);
        }
        fs::create_dir_all(path.parent().ok_or("Invalid FS22 recovery path")?)
            .map_err(|e| e.to_string())?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_vec(&next).map_err(|e| e.to_string())?)
            .and_then(|()| fs::rename(tmp, path))
            .map_err(|e| format!("Could not save FS22 recovery data: {e}"))?;
        self.entries = next;
        Ok(())
    }
    fn apply(
        &mut self,
        io: &impl protocol::Transport,
        id: &str,
        desired: Option<&Assignment>,
        explicit: bool,
    ) -> Result<Vec<u8>, String> {
        let current = read(io)?;
        let previous = self.entries.get(id);
        let ours = previous.filter(|p| {
            [&p.original, &p.before, &p.requested]
                .iter()
                .any(|r| equivalent(r, &current))
        });
        if previous.is_some() && ours.is_none() && !explicit {
            return Err("The onboard assignment changed outside G Nexus. Save to use the current assignment as the new original.".into());
        }
        let original = ours.map_or_else(|| current.clone(), |p| p.original.clone());
        let wanted = match desired {
            Some(assignment) => assignment.record()?,
            None => original.clone(),
        };
        if !equivalent(&current, &wanted) {
            if !protocol::restorable(&original) || !protocol::restorable(&current) {
                return Err(
                    "This onboard assignment cannot be backed up and restored by G Nexus.".into(),
                );
            }
            self.update(
                id,
                Some(Original {
                    original: original.clone(),
                    before: current.clone(),
                    requested: wanted.clone(),
                }),
            )?;
            let applied = write_verified(io, &wanted)?;
            if equivalent(&original, &applied) {
                self.update(id, None)?;
            }
            Ok(applied)
        } else {
            if previous.is_some() && equivalent(&current, &original) {
                self.update(id, None)?;
            }
            Ok(current)
        }
    }
}
struct Session {
    id: String,
    dev: HidDevice,
}

fn detect(api: &HidApi) -> Result<Option<&hidapi::DeviceInfo>, String> {
    let mut devices = api.device_list().filter(|i| {
        i.vendor_id() == 0x3553
            && i.product_id() == 0xb001
            && i.interface_number() == 1
            && i.usage_page() == 1
            && i.usage() == 0
    });
    let Some(info) = devices.next() else {
        return Ok(None);
    };
    if devices.next().is_some() {
        return Err("Connect one PCsensor foot switch to configure it.".into());
    }
    Ok(Some(info))
}
fn open(api: &HidApi, info: &hidapi::DeviceInfo) -> Result<Session, String> {
    let dev = info
        .open_device(api)
        .map_err(|e| format!("Could not open FS22: {e}"))?;
    // Windows reconstructs the same unnumbered eight-byte reports from HID caps.
    let mut descriptor = [0; 256];
    let n = dev
        .get_report_descriptor(&mut descriptor)
        .map_err(|e| e.to_string())?;
    let native: &[u8] = &[
        5, 1, 9, 0, 0xa1, 1, 9, 1, 0x15, 0, 0x25, 0xff, 0x95, 8, 0x75, 8, 0x81, 2, 9, 1, 0x91, 2,
        0xc0,
    ];
    let windows: &[u8] = &[
        5, 1, 9, 0, 0xa1, 1, 9, 1, 0x15, 0, 0x25, 0xff, 0x75, 8, 0x95, 8, 0x81, 2, 9, 1, 0x15, 0,
        0x25, 0xff, 0x75, 8, 0x95, 8, 0x91, 2, 0xc0,
    ];
    if ![windows, native].contains(&&descriptor[..n]) {
        return Err("Unrecognized FS22 configuration interface".into());
    }
    Ok(Session {
        id: info.path().to_string_lossy().into_owned(),
        dev,
    })
}
fn different(a: &Target, b: &Target) -> bool {
    a.id != b.id || a.generation != b.generation
}
fn update_onboard(status: &mut Status, result: Result<Vec<u8>, String>) -> Result<(), String> {
    match result {
        Ok(data) => {
            status.onboard = Some(protocol::label(&data));
            status.error = None;
            Ok(())
        }
        Err(e) => {
            status.error = Some(e.clone());
            status.onboard = None;
            Err(e)
        }
    }
}

pub fn spawn(
    commands: Receiver<Save>,
    publish: impl Fn(Status) + Send + 'static,
    shared: Arc<Shared>,
    config: Option<PathBuf>,
    stop: Arc<AtomicBool>,
) -> std::io::Result<JoinHandle<()>> {
    thread::Builder::new().name("fs22".into()).spawn(move || {
        let mut api = crate::platform::HidInventory::new().ok();
        let mut journal = Journal::open(config.as_deref());
        let mut session: Option<Session> = None;
        let mut target = shared.target();
        let mut status = Status {
            app_profile: target.id.clone(),
            assignment: shared.devices(&target.id).pedal,
            ..Default::default()
        };
        let mut published = None;
        let mut discovery = Instant::now();
        let mut apply_at = None;
        while !stop.load(Ordering::Relaxed) {
            if Instant::now() >= discovery {
                discovery = Instant::now() + Duration::from_secs(2);
                if api.is_none() {
                    api = crate::platform::HidInventory::new().ok();
                }
                if let Some(api) = &mut api {
                    let scan = api
                        .refresh_devices()
                        .map_err(|e| e.to_string())
                        .and_then(|()| {
                            let detected = detect(api);
                            status.connected = !matches!(detected, Ok(None));
                            let info = detected?;
                            if session.as_ref().is_some_and(|s| {
                                info.is_some_and(|i| i.path().to_bytes() == s.id.as_bytes())
                            }) {
                                return Ok(());
                            }
                            session = info.map(|i| open(api, i)).transpose()?;
                            status.onboard = None;
                            status.error = None;
                            if session.is_some() {
                                apply_at = Some(Instant::now());
                            }
                            Ok(())
                        });
                    if let Err(e) = scan {
                        session = None;
                        status.onboard = None;
                        status.error = Some(e);
                    }
                }
            }
            let active = shared.target();
            if different(&active, &target) {
                target = active;
                status.app_profile = target.id.clone();
                status.assignment = shared.devices(&target.id).pedal;
                status.error = None;
                apply_at = Some(Instant::now() + Duration::from_millis(350));
            }
            if apply_at.is_some_and(|t| Instant::now() >= t) {
                apply_at = None;
                if let Some(s) = &session {
                    let result = journal
                        .as_mut()
                        .map_err(|e| e.clone())
                        .and_then(|j| j.apply(&s.dev, &s.id, status.assignment.as_ref(), false));
                    let _ = update_onboard(&mut status, result);
                }
            }
            if published.as_ref() != Some(&status) {
                publish(status.clone());
                published = Some(status.clone());
            }
            let cmd = match commands.recv_timeout(Duration::from_millis(80)) {
                Ok(c) => c,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break,
            };
            let result = (|| {
                let s = session.as_ref().ok_or_else(|| {
                    status
                        .error
                        .clone()
                        .unwrap_or_else(|| "Connect the FS22 before saving".into())
                })?;
                if cmd.profile != target.id || different(&target, &shared.target()) {
                    return Err("Return to the app profile you were editing before saving.".into());
                }
                let j = journal.as_mut().map_err(|e| e.clone())?;
                let applied = j.apply(&s.dev, &s.id, cmd.assignment.as_ref(), true);
                if let Err(e) = update_onboard(&mut status, applied) {
                    // A lost acknowledgement can follow a successful write.
                    // Reconcile it against the saved profile before returning.
                    if j.entries.contains_key(&s.id) {
                        let rollback = j.apply(&s.dev, &s.id, status.assignment.as_ref(), false);
                        update_onboard(&mut status, rollback)
                            .map_err(|r| format!("{e}. Recovery: {r}"))?;
                    }
                    return Err(e);
                }
                if let Err(e) =
                    shared.save_device(&cmd.profile, |slot| slot.pedal = cmd.assignment.clone())
                {
                    let rollback = j.apply(&s.dev, &s.id, status.assignment.as_ref(), false);
                    update_onboard(&mut status, rollback).map_err(|r| {
                        format!("{e}. Restoring the previous assignment failed: {r}")
                    })?;
                    return Err(e);
                }
                status.assignment = cmd.assignment;
                apply_at = None;
                Ok(())
            })();
            if let Err(e) = &result {
                status.error = Some(e.clone());
            }
            publish(status.clone());
            published = Some(status.clone());
            let _ = cmd.reply.send(result.map(|()| status.clone()));
        }
        if let (Some(s), Ok(j)) = (session, journal.as_mut())
            && j.entries.contains_key(&s.id)
            && let Err(e) = j.apply(&s.dev, &s.id, None, false)
        {
            log::warn!("Could not restore FS22: {e}");
        }
    })
}

#[cfg(test)]
mod tests;
