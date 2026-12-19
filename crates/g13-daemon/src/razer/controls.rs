//! Transactional, temporary device controls and PC action routing.
use super::{
    config::{self, Controls, Profile, Record},
    protocol::{self as p, Report},
};
use crate::{
    engine::action::Action,
    keycode::KeyCode,
    platform::InputInjector,
    remap::{Observed, Service},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
    time::Instant,
};

type Io<'a> = dyn FnMut(Report) -> Result<Report, String> + 'a;
pub(super) trait Routing {
    fn configure_observed(
        &mut self,
        keys: crate::remap::Assignments,
        observer: crate::remap::Observer,
    ) -> Result<(), String>;
    fn is_active(&self) -> bool;
}
impl Routing for Service {
    fn configure_observed(
        &mut self,
        keys: crate::remap::Assignments,
        observer: crate::remap::Observer,
    ) -> Result<(), String> {
        Service::configure_observed(self, keys, observer)
    }
    fn is_active(&self) -> bool {
        Service::is_active(self)
    }
}
#[derive(Default)]
struct Snapshot {
    dpi: Option<[u16; 2]>,
    stages: Option<Report>,
    polling: Option<u16>,
    buttons: BTreeMap<u8, Record>,
}
impl Snapshot {
    fn capture(
        &mut self,
        io: &mut Io<'_>,
        plan: &config::Plan,
        polling: bool,
    ) -> Result<(), String> {
        // Read everything needed for recovery before the first write.
        if self.dpi.is_none() {
            p::ensure_normal_mode(io)?;
            let dpi = p::read_dpi(&io(p::dpi())?)?;
            let stages = io(p::stages())?;
            p::restore_stages(&stages, dpi)?;
            self.stages = Some(stages);
            self.dpi = Some(dpi);
        }
        if polling && self.polling.is_none() {
            self.polling = Some(match io(p::polling())?[9] {
                1 => 1000,
                2 => 500,
                8 => 125,
                _ => return Err("Unknown original polling rate".into()),
            });
        }
        for &id in plan.records.keys() {
            if let std::collections::btree_map::Entry::Vacant(e) = self.buttons.entry(id) {
                e.insert(p::read_button(id, &io(p::button(id))?)?);
            }
        }
        Ok(())
    }
    fn restore(&mut self, io: &mut Io<'_>) -> Result<(), String> {
        if self.dpi.is_none() {
            return Ok(());
        }
        // Mode cycling releases reports held by firmware before rebinding.
        let mut errors = Vec::new();
        for packet in [p::set_mode(true), p::set_mode(false)]
            .into_iter()
            .filter(|_| !self.buttons.is_empty())
        {
            if let Err(e) = io(packet) {
                errors.push(e);
            }
        }
        for (&id, &record) in &self.buttons {
            if let Err(e) = io(p::set_button(id, record)) {
                errors.push(e);
            }
        }
        // Live table 1 survives the mode reload. Flush the previous binding's
        // held report after writing, then restore volatile DPI/stages.
        for packet in [p::set_mode(true), p::set_mode(false)]
            .into_iter()
            .filter(|_| !self.buttons.is_empty())
        {
            if let Err(e) = io(packet) {
                errors.push(e);
            }
        }
        if let (Some(table), Some(dpi)) = (&self.stages, self.dpi)
            && let Err(e) = p::restore_stages(table, dpi).and_then(&mut *io)
        {
            errors.push(e);
        }
        if let Some([x, y]) = self.dpi
            && let Err(e) = io(p::set_dpi(x, y))
        {
            errors.push(e);
        }
        if let Some(rate) = self.polling
            && let Err(e) = p::set_polling(rate).and_then(&mut *io)
        {
            errors.push(e);
        }
        if errors.is_empty() {
            *self = Self::default();
            Ok(())
        } else {
            Err(format!(
                "Naga settings restoration incomplete: {}",
                errors.join("; ")
            ))
        }
    }
}

pub(super) struct Controller<R: Routing = Service> {
    snapshot: Snapshot,
    // Only valid for the current connection and plate, after full readback.
    verified: Option<(u8, BTreeMap<u8, Record>)>,
    sensor_retry: super::UsbRetry,
    remap: R,
    tx: Sender<Observed>,
    rx: Receiver<Observed>,
    profile: Option<Profile>,
    specials: BTreeMap<KeyCode, String>,
    held: BTreeSet<KeyCode>,
    pub plate: u8,
    pub stage: usize,
    pub dpi: Option<u16>,
    pub last_input: Option<String>,
    pub error: Option<String>,
    pub generation: u64,
    attempted: Option<(Profile, u8)>,
    suspended: bool,
    host_actions: bool,
    emergency_paused: bool,
    base_dpi: u16,
    dpi_announced: bool,
}
impl Controller<Service> {
    pub fn new(injector: Arc<dyn InputInjector>) -> Self {
        let mut controller = Self::with_router(Service::naga(injector));
        controller.plate = 0;
        controller
    }
    pub fn input_handler(&self) -> crate::platform::NagaInput {
        self.remap.naga_input()
    }
}
impl<R: Routing> Controller<R> {
    fn with_router(remap: R) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            snapshot: Snapshot::default(),
            verified: None,
            sensor_retry: Default::default(),
            remap,
            tx,
            rx,
            profile: None,
            specials: BTreeMap::new(),
            held: BTreeSet::new(),
            plate: 3,
            stage: 0,
            dpi: None,
            last_input: None,
            error: None,
            generation: 0,
            attempted: None,
            suspended: false,
            host_actions: false,
            emergency_paused: false,
            base_dpi: 1600,
            dpi_announced: false,
        }
    }
    pub fn active(&self) -> bool {
        self.profile.is_some() && !self.suspended
    }
    pub fn needs_keys(&self) -> bool {
        self.host_actions
    }
    pub fn sensor_pending(&self) -> bool {
        self.sensor_retry.at.is_some()
    }
    pub fn name(&self) -> Option<String> {
        self.profile.as_ref().map(|p| p.name.clone())
    }
    pub fn waiting_for_usb(&self) -> bool {
        !self.emergency_paused && self.error.as_deref().is_some_and(p::usb_timeout)
    }
    // Keep the hardware originals for the next responsive session. Release
    // software outputs now, including macro keys held when the link was lost.
    pub fn pause_offline(&mut self) -> Result<(), String> {
        self.invalidate_buttons();
        if self.snapshot.dpi.is_some() || self.profile.is_some() {
            self.quiet()?;
        }
        self.profile = None;
        self.specials.clear();
        self.dpi = None;
        self.dpi_announced = false;
        self.host_actions = false;
        self.suspended = true;
        Ok(())
    }
    fn quiet(&mut self) -> Result<(), String> {
        // Keep reserved keys swallowed while releasing every macro/output.
        let keys = config::TRIGGERS
            .into_iter()
            .map(|k| (k, Action::None))
            .collect();
        self.remap.configure_observed(keys, Some(self.tx.clone()))?;
        self.held.clear();
        while self.rx.try_recv().is_ok() {}
        Ok(())
    }
    fn stop_after_error(&mut self, io: &mut Io<'_>, error: &str) -> Result<(), String> {
        if p::usb_timeout(error) {
            self.pause_offline()
        } else {
            self.release(io)
        }
    }
    pub fn release(&mut self, io: &mut Io<'_>) -> Result<(), String> {
        self.invalidate_buttons();
        if self.snapshot.dpi.is_none() && self.profile.is_none() {
            return Ok(());
        }
        self.quiet()?;
        self.generation += 1;
        let result = self.snapshot.restore(io);
        self.profile = None;
        self.specials.clear();
        self.dpi = None;
        self.dpi_announced = false;
        self.host_actions = false;
        // Retain suppression if recovery must be retried.
        if result.is_ok() {
            self.remap.configure_observed(BTreeMap::new(), None)?;
        }
        result
    }
    fn invalidate_buttons(&mut self) {
        self.verified = None;
        self.sensor_retry = Default::default();
    }
    fn apply(&mut self, io: &mut Io<'_>, profile: &Profile, plate: u8) -> Result<(), String> {
        self.last_input = None;
        let mut plan = config::plan(profile, plate)?;
        if let Some((old_plate, live)) = &self.verified
            && *old_plate == plate
            && (profile.polling.is_none() || self.snapshot.polling.is_some())
            && plan.reuse_buttons(plate, live, &self.snapshot.buttons)
        {
            // Configuring the player releases the old chord before activating
            // the new one. Do this before any potentially blocking USB call.
            self.route(plan, profile, plate)?;
            self.sensor_retry = Default::default();
            return self.switch_sensor(io, profile);
        }
        self.invalidate_buttons();
        // Capturing the first snapshot can now leave stale driver mode. Mark
        // possible lighting changes even if that preparation later fails.
        self.generation += 1;
        if self.snapshot.dpi.is_some() && self.waiting_for_usb() {
            p::ensure_normal_mode(io)?;
        }
        // Release host shortcuts before a potentially slow snapshot read when
        // switching profiles. A held Ctrl must not follow focus into another app.
        if self.host_actions {
            self.quiet()?;
        }
        self.snapshot
            .capture(io, &plan, profile.polling.is_some())?;
        if !self.host_actions {
            self.quiet()?;
        }
        if !self.snapshot.buttons.is_empty() {
            io(p::set_mode(true))?;
            io(p::set_mode(false))?;
        }
        // Restore overrides omitted by the new profile, including the previous plate.
        for (&id, &old) in &self.snapshot.buttons {
            let record = plan.records.get(&id).copied().unwrap_or(old);
            io(p::set_button(id, record))?;
        }
        // Store 1 is the live persistent table. Reload it and release reports
        // left held by the old binding before verifying and setting DPI.
        if !self.snapshot.buttons.is_empty() {
            io(p::set_mode(true))?;
            io(p::set_mode(false))?;
        }
        for (&id, &old) in &self.snapshot.buttons {
            let record = plan.records.get(&id).copied().unwrap_or(old);
            if p::read_button(id, &io(p::button(id))?)? != record {
                return Err(format!("Button {id:#x} did not confirm its assignment"));
            }
        }
        self.apply_sensor(io, profile)?;
        self.verified = Some((plate, std::mem::take(&mut plan.records)));
        self.route(plan, profile, plate)?;
        log::info!(
            "Naga controls applied: {} at {} DPI, side plate {}",
            profile.name, self.base_dpi, plate
        );
        Ok(())
    }
    fn apply_sensor(&mut self, io: &mut Io<'_>, profile: &Profile) -> Result<(), String> {
        io(p::set_stages(&profile.dpi, profile.default_stage)?)?;
        let dpi = profile.dpi[profile.default_stage];
        io(p::set_dpi(dpi, dpi))?;
        if p::read_dpi(&io(p::dpi())?)? != [dpi, dpi] {
            return Err("Mouse did not confirm its DPI".into());
        }
        if let Some(rate) = profile.polling.or(self.snapshot.polling) {
            io(p::set_polling(rate)?)?;
        }
        self.stage = profile.default_stage;
        self.dpi = Some(dpi);
        self.base_dpi = dpi;
        Ok(())
    }
    fn switch_sensor(&mut self, io: &mut Io<'_>, profile: &Profile) -> Result<(), String> {
        match self.apply_sensor(io, profile) {
            Err(e) if p::usb_timeout(&e) => {
                // The button table is still confirmed. Retrying the sensor
                // must not clear the router or replay persistent commands.
                self.sensor_retry.failed(Instant::now());
                self.dpi = None;
                log::warn!("Naga sensor update delayed for {}: {e}", profile.name);
            }
            Err(e) => return Err(e),
            Ok(()) => {
                self.sensor_retry = Default::default();
                log::info!("Naga profile switched: {} at {} DPI, buttons reused",
                    profile.name, self.base_dpi);
            }
        }
        Ok(())
    }
    fn route(&mut self, plan: config::Plan, profile: &Profile, plate: u8) -> Result<(), String> {
        self.host_actions = !plan.assignments.is_empty();
        self.remap
            .configure_observed(plan.assignments, Some(self.tx.clone()))?;
        self.held.clear();
        while self.rx.try_recv().is_ok() {}
        self.specials = plan.specials;
        self.profile = Some(profile.clone());
        self.plate = plate;
        Ok(())
    }
    #[cfg(test)]
    fn tick(
        &mut self,
        io: &mut Io<'_>,
        controls: &mut Controls,
        exe: Option<&str>,
        blocked: bool,
    ) -> bool {
        let index = controls.choose(exe);
        self.tick_profile(io, controls, index, blocked)
    }

    pub fn tick_profile(
        &mut self,
        io: &mut Io<'_>,
        controls: &mut Controls,
        index: usize,
        blocked: bool,
    ) -> bool {
        let p = &controls.profiles[index];
        let plate = if controls.plate == 0 {
            self.plate
        } else {
            controls.plate
        };
        if !controls.enabled || blocked {
            if let Err(e) = self.release(io) {
                self.error = Some(e);
            } else {
                self.error = None;
            }
            self.attempted = None;
            self.suspended = false;
            if !controls.enabled {
                self.emergency_paused = false;
            }
            return false;
        }
        if self.emergency_paused {
            return false;
        }
        if plate == 0 {
            self.error =
                Some("Select the Naga side plate: automatic detection is unavailable".into());
            return false;
        }
        let changed_profile = self
            .attempted
            .as_ref()
            .is_none_or(|(last, old_plate)| last != p || *old_plate != plate);
        let retry_sensor = self.sensor_pending() && !self.sensor_retry.waiting(Instant::now());
        // An emergency shortcut may have stopped the player between ticks.
        // Never re-arm it just because the foreground changed at the same time.
        let paused = self.host_actions && !self.remap.is_active();
        if !paused && (changed_profile || retry_sensor) {
            self.attempted = Some((p.clone(), plate));
            self.suspended = false;
            let result = if changed_profile {
                self.apply(io, p, plate)
            } else {
                self.switch_sensor(io, p)
            };
            match result {
                Ok(()) => self.error = None,
                Err(e) => {
                    // Capture failures on a later profile must also stop the previous
                    // profile's macros and undo its temporary settings.
                    let restored = self.stop_after_error(io, &e);
                    self.error = Some(match restored {
                        Ok(()) => e,
                        Err(r) => format!("{e}. {r}"),
                    });
                    if let Some(error) = &self.error {
                        log::warn!("Naga controls could not be applied: {error}");
                    }
                    self.suspended = true;
                }
            }
        }
        if self.suspended {
            return false;
        }
        if paused || (self.host_actions && !self.remap.is_active()) {
            let _ = self.release(io);
            self.suspended = true;
            self.emergency_paused = true;
            self.error =
                Some("Controls paused by the emergency shortcut. Save controls to resume.".into());
            return false;
        }
        let mut changed = false;
        while let Ok(event) = self.rx.try_recv() {
            let (key, down) = match event {
                Observed::Pause => {
                    let restored = self.release(io);
                    self.suspended = true;
                    self.emergency_paused = true;
                    self.error = Some(match restored {
                        Ok(()) => {
                            "Controls paused by the emergency shortcut. Save controls to resume."
                                .into()
                        }
                        Err(e) => format!("Controls paused. {e}"),
                    });
                    break;
                }
                Observed::Reset => {
                    self.held.clear();
                    if self.sensor_pending() {
                        continue;
                    }
                    let dpi = self.base_dpi;
                    if self.dpi != Some(dpi) {
                        if let Err(e) = io(p::set_dpi(dpi, dpi)) {
                            self.error = Some(e);
                        } else {
                            self.dpi = Some(dpi);
                        }
                    }
                    continue;
                }
                Observed::Key(k, d) => (k, d),
            };
            let fresh = if down {
                self.held.insert(key)
            } else {
                self.held.remove(&key)
            };
            if !fresh {
                continue;
            }
            let label = match self.specials.get(&key).map(String::as_str) {
                Some("dpi_up") => "DPI up",
                Some("dpi_down") => "DPI down",
                Some("dpi_cycle") => "Cycle DPI",
                Some("dpi_default") => "Default DPI",
                Some("dpi_shift") => "DPI shift",
                Some("profile_next") => "Next profile",
                Some("profile_previous") => "Previous profile",
                _ => "Mapped button",
            };
            self.last_input = Some(format!(
                "{label} {}",
                if down { "pressed" } else { "released" }
            ));
            let Some(special) = self.specials.get(&key).cloned() else {
                continue;
            };
            if !down && special != "dpi_shift" {
                continue;
            }
            if special.starts_with("profile_") && down {
                let next = if special == "profile_next" {
                    (index + 1) % controls.profiles.len()
                } else {
                    (index + controls.profiles.len() - 1) % controls.profiles.len()
                };
                controls.selected_profile = controls.profiles[next].id.clone();
                controls.automatic = false;
                changed = true;
                break;
            }
            if self.sensor_pending() {
                continue;
            }
            let previous = self.stage;
            // A stock DPI button may have changed sensitivity since the last
            // health poll. Capture it before entering a temporary shift.
            if special == "dpi_shift"
                && down
                && self
                    .held
                    .iter()
                    .filter(|k| self.specials.get(k).is_some_and(|s| s == "dpi_shift"))
                    .count()
                    == 1
            {
                // Once the sensor has announced its DPI, the feature getter
                // must not replace that value with the last software setting.
                let current = if self.dpi_announced {
                    Ok([self.base_dpi; 2])
                } else {
                    io(p::dpi()).and_then(|r| p::read_dpi(&r))
                };
                match current {
                    Ok([dpi, _]) => {
                        self.base_dpi = dpi;
                        if let Some(i) = p.dpi.iter().position(|d| *d == dpi) {
                            self.stage = i;
                        }
                    }
                    Err(e) => {
                        let _ = self.stop_after_error(io, &e);
                        self.error = Some(e);
                        self.suspended = true;
                        break;
                    }
                }
            }
            match special.as_str() {
                "dpi_up" => self.stage = (self.stage + 1).min(p.dpi.len() - 1),
                "dpi_down" => self.stage = self.stage.saturating_sub(1),
                "dpi_cycle" => self.stage = (self.stage + 1) % p.dpi.len(),
                "dpi_default" => self.stage = p.default_stage,
                _ => (),
            }
            if special != "dpi_shift" {
                self.base_dpi = p.dpi[self.stage];
            }
            let shifted = self
                .held
                .iter()
                .any(|k| self.specials.get(k).is_some_and(|s| s == "dpi_shift"));
            let dpi = if shifted { p.shift_dpi } else { self.base_dpi };
            let stage_result = if special != "dpi_shift" && previous != self.stage {
                io(p::set_stages(&p.dpi, self.stage).expect("validated stages")).map(|_| ())
            } else {
                Ok(())
            };
            let changed = stage_result
                .and_then(|_| io(p::set_dpi(dpi, dpi)))
                .and_then(|_| {
                    let actual = p::read_dpi(&io(p::dpi())?)?;
                    if actual != [dpi, dpi] {
                        return Err(format!("Mouse did not confirm {dpi} DPI"));
                    }
                    Ok(())
                });
            match changed {
                Ok(_) => self.dpi = Some(dpi),
                Err(e) => {
                    let _ = self.stop_after_error(io, &e);
                    self.error = Some(format!("Naga sensitivity change failed: {e}"));
                    self.suspended = true;
                    break;
                }
            }
        }
        changed
    }
    pub fn refresh_dpi(&mut self, io: &mut Io<'_>) {
        if !self.active()
            || self.sensor_pending()
            || self.dpi_announced
            || self
                .held
                .iter()
                .any(|k| self.specials.get(k).is_some_and(|s| s == "dpi_shift"))
        {
            return;
        }
        if let Ok([dpi, _]) = io(p::dpi()).and_then(|r| p::read_dpi(&r)) {
            self.dpi = Some(dpi);
            self.base_dpi = dpi;
            if let Some(profile) = &self.profile
                && let Some(i) = profile.dpi.iter().position(|d| *d == dpi)
            {
                self.stage = i;
            }
        }
    }
    pub fn observe_dpi(&mut self, [dpi, _]: [u16; 2]) {
        if !self.active() || self.sensor_pending() {
            return;
        }
        self.dpi_announced = true;
        self.dpi = Some(dpi);
        // Shift notifications describe the temporary sensitivity, not the
        // sensitivity to restore when the last shift button is released.
        if !self
            .held
            .iter()
            .any(|k| self.specials.get(k).is_some_and(|s| s == "dpi_shift"))
        {
            self.base_dpi = dpi;
            if let Some(profile) = &self.profile
                && let Some(i) = profile.dpi.iter().position(|d| *d == dpi)
            {
                self.stage = i;
            }
        }
    }
    pub fn retry(&mut self) {
        self.invalidate_buttons();
        self.attempted = None;
        self.emergency_paused = false;
    }
    pub fn reconnect(&mut self) {
        self.invalidate_buttons();
        // The hook can pause while the HID worker is blocked. Carry that
        // decision across automatic retries, discarding obsolete button edges.
        if self
            .rx
            .try_iter()
            .any(|event| matches!(event, Observed::Pause))
        {
            self.emergency_paused = true;
            self.error =
                Some("Controls paused by the emergency shortcut. Save controls to resume.".into());
        }
        self.attempted = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Default)]
    struct FakeRouter {
        active: bool,
        configurations: usize,
        assignments: crate::remap::Assignments,
    }
    impl Routing for FakeRouter {
        fn configure_observed(
            &mut self,
            a: crate::remap::Assignments,
            _: crate::remap::Observer,
        ) -> Result<(), String> {
            self.active = !a.is_empty();
            self.assignments = a;
            self.configurations += 1;
            Ok(())
        }
        fn is_active(&self) -> bool {
            self.active
        }
    }
    struct Mouse {
        dpi: [u16; 2],
        table: Report,
        rate: u8,
        buttons: BTreeMap<u8, Record>,
        fail: Option<(u8, u8)>,
        writes: usize,
        resets_dpi_on_mode: bool,
        resets_buttons_on_mode: bool,
        live_buttons: BTreeSet<u8>,
        mode_writes: usize,
        mode: u8,
    }
    impl Default for Mouse {
        fn default() -> Self {
            Self {
                dpi: [800, 900],
                table: p::set_stages(&[400, 800], 1).unwrap(),
                rate: 2,
                buttons: [(0x40, [1, 1, 4, 0, 0, 0, 0]), (0x41, [1, 1, 5, 0, 0, 0, 0])].into(),
                fail: None,
                writes: 0,
                resets_dpi_on_mode: false,
                resets_buttons_on_mode: false,
                live_buttons: BTreeSet::new(),
                mode_writes: 0,
                mode: 0,
            }
        }
    }
    impl Mouse {
        fn call(&mut self, mut r: Report) -> Result<Report, String> {
            let cmd = (r[7], r[8]);
            if self.fail == Some(cmd) {
                self.fail = None;
                return Err("simulated transfer failure".into());
            }
            if r[8] & 0x80 == 0 {
                self.writes += 1;
            }
            match cmd {
                (0, 4) => {
                    self.mode = r[9];
                    self.mode_writes += 1;
                    if r[9] == 0 && self.resets_dpi_on_mode {
                        self.dpi = [6400, 6400];
                        self.table = p::set_stages(&[6400], 0).unwrap();
                    }
                    if r[9] == 0
                        && self.resets_buttons_on_mode
                        && !self.live_buttons.contains(&0x40)
                    {
                        self.buttons.insert(0x40, [2, 2, 0, 0x1e, 0, 0, 0]);
                    }
                }
                (0, 0x84) => r[9] = self.mode,
                (4, 0x85) => {
                    r[10..12].copy_from_slice(&self.dpi[0].to_be_bytes());
                    r[12..14].copy_from_slice(&self.dpi[1].to_be_bytes());
                }
                (4, 5) => {
                    self.dpi = [
                        u16::from_be_bytes([r[10], r[11]]),
                        u16::from_be_bytes([r[12], r[13]]),
                    ]
                }
                (4, 0x86) => r[9..47].copy_from_slice(&self.table[9..47]),
                (4, 6) => self.table = r,
                (0, 0x85) => r[9] = self.rate,
                (0, 5) => self.rate = r[9],
                (2, 0x8c) => {
                    let id = r[10];
                    r[12..19].copy_from_slice(self.buttons.get(&id).unwrap_or(&[0; 7]));
                }
                (2, 0x0c) => {
                    if r[9] == 1 {
                        self.live_buttons.insert(r[10]);
                    }
                    self.buttons.insert(r[10], r[12..19].try_into().unwrap());
                }
                _ => (),
            }
            Ok(r)
        }
    }
    fn key(s: &str) -> Option<config::Binding> {
        Some(config::Binding::Action(
            crate::profiles::format::ActionDto::Chord(s.into()),
        ))
    }
    #[cfg(windows)]
    fn number_row_profiles() -> (Controls, Mouse) {
        let mut mouse = Mouse::default();
        mouse.buttons.insert(3, [1, 1, 3, 0, 0, 0, 0]);
        mouse.buttons.insert(0x35, [14, 3, 105, 0, 20, 0, 0]);
        let desktop = Profile {
            buttons: [(3, key("Tab")), (0x35, key("NumLock"))].into(),
            dpi: vec![3200, 6400, 7000, 8000],
            default_stage: 3,
            ..Default::default()
        };
        let mut game = Profile {
            id: "game".into(),
            name: "Game".into(),
            apps: vec!["game.exe".into()],
            dpi: vec![3200, 6400, 8000],
            default_stage: 1,
            ..desktop.clone()
        };
        let keys = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "Minus", "Equal"];
        for (i, name) in keys.iter().enumerate() {
            let id = 0x40 + i as u8;
            let crate::keycode::HidUsage::Key(usage) = KeyCode::parse(name).unwrap().hid()
                else { unreachable!() };
            mouse.buttons.insert(id, config::keyboard(0, usage));
            game.buttons.insert(id, key(&format!("LeftCtrl+{name}")));
        }
        (Controls { enabled: true, profiles: vec![desktop, game], ..Default::default() }, mouse)
    }

    #[cfg(windows)]
    #[test]
    fn repeated_number_row_switches_only_send_three_sensor_reports_and_restore_on_exit() {
        let (mut settings, mut mouse) = number_row_profiles();
        let original = mouse.buttons.clone();
        let mut c = Controller::with_router(FakeRouter::default());
        for exe in [None, Some("game.exe")] {
            c.tick(&mut |r| mouse.call(r), &mut settings, exe, false);
        }
        let live = mouse.buttons.clone();
        let generation = c.generation;
        for n in 0..40 {
            let game = n % 2 == 1;
            let mut packets = Vec::new();
            c.tick(&mut |r| {
                packets.push((r[7], r[8]));
                mouse.call(r)
            }, &mut settings, game.then_some("game.exe"), false);
            assert_eq!(packets, [(4, 6), (4, 5), (4, 0x85)]);
            assert_eq!(mouse.buttons, live);
            assert_eq!(generation, c.generation);
            assert_eq!(mouse.dpi, [if game {6400} else {8000}; 2]);
            assert_eq!(mouse.table[11], if game {3} else {4});
            assert!(c.active() && c.needs_keys());
            assert_eq!(c.remap.assignments.len(), 12);
            assert_eq!(c.remap.assignments[&KeyCode::F14],
                Action::key(if game {"LeftCtrl+2"} else {"2"}));
            assert_eq!(c.remap.assignments[&KeyCode::F24],
                Action::key(if game {"LeftCtrl+Equal"} else {"Equal"}));
        }
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        settings.enabled = false;
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert_eq!(mouse.buttons, original);
        assert_eq!(mouse.dpi, [800, 900]);
        assert!(!c.remap.active && c.verified.is_none());
    }

    #[cfg(windows)]
    #[test]
    fn timed_out_sensor_switch_keeps_new_keys_and_retries_only_the_sensor() {
        let (mut settings, mut mouse) = number_row_profiles();
        let mut c = Controller::with_router(FakeRouter::default());
        c.tick(&mut |r| mouse.call(r), &mut settings, Some("game.exe"), false);
        c.tick(&mut |r| {
            assert_eq!(r[7..9], [4, 6]);
            Err("Naga USB timeout 04/06 send".into())
        }, &mut settings, None, false);
        assert!(c.active() && c.sensor_pending() && !c.waiting_for_usb());
        assert_eq!(c.remap.assignments[&KeyCode::F14], Action::key("2"));
        let configs = c.remap.configurations;
        c.tick(&mut |_| panic!("must back off"), &mut settings, None, false);
        c.observe_dpi([6400; 2]);
        assert_eq!(c.dpi, None);
        c.sensor_retry.at = Some(Instant::now());
        c.tick(&mut |r| {
            assert_eq!(r[7], 4);
            mouse.call(r)
        }, &mut settings, None, false);
        assert_eq!(c.dpi, Some(8000));
        assert!(!c.sensor_pending());
        assert_eq!(configs, c.remap.configurations);
    }

    #[cfg(windows)]
    #[test]
    fn focus_change_does_not_rearm_an_emergency_stopped_router() {
        let (mut settings, mut mouse) = number_row_profiles();
        let mut c = Controller::with_router(FakeRouter::default());
        c.tick(&mut |r| mouse.call(r), &mut settings, Some("game.exe"), false);
        c.remap.active = false;
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert!(c.emergency_paused && !c.active() && !c.remap.active);
        assert!(c.verified.is_none());
    }

    #[cfg(windows)]
    #[test]
    fn nonstock_original_and_new_connection_force_hardware_verification() {
        let (mut settings, mut mouse) = number_row_profiles();
        mouse.buttons.insert(0x4b, config::keyboard(1, 0x2e));
        let original = mouse.buttons.clone();
        let mut c = Controller::with_router(FakeRouter::default());
        c.tick(&mut |r| mouse.call(r), &mut settings, Some("game.exe"), false);
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        for id in 0x40..=0x4b {
            assert_eq!(mouse.buttons[&id], original[&id]);
        }
        assert!(!c.needs_keys());
        for explicit_save in [true, false] {
            if explicit_save { c.retry(); } else { c.reconnect(); }
            let modes = mouse.mode_writes;
            c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
            assert!(mouse.mode_writes > modes);
        }
    }

    #[test]
    fn invalid_original_selection_does_not_block_profile_or_original_dpi_restoration() {
        let mut mouse = Mouse {
            dpi: [3200; 2],
            ..Default::default()
        };
        mouse.table = p::set_stages(&[3600, 4600, 6400], 0).unwrap();
        mouse.table[10] = 4;
        let records = mouse.table[12..47].to_vec();
        let mut controller = Controller::with_router(FakeRouter::default());
        let mut settings = Controls {
            enabled: true,
            ..Default::default()
        };
        settings.profiles[0].buttons.insert(3, key("Tab"));
        settings.profiles[0].dpi = vec![3200, 6400, 7000];
        settings.profiles[0].default_stage = 1;
        controller.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert!(controller.active(), "{:?}", controller.error);
        assert_eq!(mouse.dpi, [6400; 2]);
        assert_eq!(mouse.buttons[&3], config::keyboard(0, 0x2b));
        controller.release(&mut |r| mouse.call(r)).unwrap();
        assert_eq!(mouse.dpi, [3200; 2]);
        assert_eq!(&mouse.table[9..12], &[0, 1, 3]);
        assert_eq!(&mouse.table[12..47], records);
    }
    #[test]
    fn failed_stale_mode_preparation_invalidates_lighting_without_button_writes() {
        let mut mouse = Mouse {
            mode: 3,
            resets_dpi_on_mode: true,
            ..Default::default()
        };
        let mut controller = Controller::with_router(FakeRouter::default());
        let mut settings = Controls {
            enabled: true,
            ..Default::default()
        };
        settings.profiles[0].buttons.insert(3, key("Tab"));
        let generation = controller.generation;
        controller.tick(
            &mut |r| {
                assert_ne!(
                    r[7..9],
                    [2, 0x0c],
                    "No binding writes after a failed mode preparation"
                );
                if r[7..9] == [4, 6] {
                    return Err("stage restoration failed".into());
                }
                mouse.call(r)
            },
            &mut settings,
            None,
            false,
        );
        assert!(!controller.active());
        assert!(
            controller
                .error
                .as_deref()
                .unwrap()
                .contains("stage restoration failed")
        );
        assert_ne!(controller.generation, generation);
        assert_eq!(mouse.dpi, [800, 900]);
    }
    #[test]
    fn stale_driver_mode_without_a_journal_allows_initial_profile_and_restoration() {
        let mut mouse = Mouse {
            mode: 3,
            resets_dpi_on_mode: true,
            ..Default::default()
        };
        let table = mouse.table;
        let mut controller = Controller::with_router(FakeRouter::default());
        let mut settings = Controls {
            enabled: true,
            ..Default::default()
        };
        settings.profiles[0].buttons.insert(3, key("Tab"));
        controller.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert!(controller.active(), "{:?}", controller.error);
        assert_eq!(mouse.mode, 0);
        assert_eq!(mouse.buttons[&3], config::keyboard(0, 0x2b));
        controller.release(&mut |r| mouse.call(r)).unwrap();
        assert_eq!(mouse.dpi, [800, 900]);
        assert_eq!(mouse.table, table);
    }
    #[test]
    fn rejected_scroll_mode_slot_is_never_queried_and_other_controls_apply() {
        let mut mouse = Mouse::default();
        let original = mouse.buttons[&0x40];
        let mut controller = Controller::with_router(FakeRouter::default());
        let mut settings = Controls {
            enabled: true,
            ..Default::default()
        };
        let profile = &mut settings.profiles[0];
        profile.dpi = vec![1600, 3200, 6400];
        profile.default_stage = 2;
        profile.buttons.insert(3, key("Tab"));
        profile.buttons.insert(0x40, key("LeftCtrl+1"));
        // Deliberately bypass deserialization to test the hardware-plan guard too.
        profile.buttons.insert(config::SCROLL_MODE_BUTTON, None);
        let mut binding_writes = Vec::new();
        let mut io = |report: Report| {
            if report[7] == 2 && report[10] == config::SCROLL_MODE_BUTTON {
                panic!("The unsupported scroll-mode binding must never be read or written");
            }
            if report[7..9] == [2, 0x0c] {
                binding_writes.push((report[10], report[12..19].to_vec()));
            }
            mouse.call(report)
        };
        controller.tick(&mut io, &mut settings, None, false);
        assert!(controller.active(), "{:?}", controller.error);
        assert_eq!(controller.dpi, Some(6400));
        controller.release(&mut io).unwrap();
        assert_eq!(mouse.buttons[&0x40], original);
        assert_eq!(mouse.buttons[&3], [0; 7]);
        assert_eq!(mouse.dpi, [800, 900]);
        assert!(binding_writes.contains(&(3, config::keyboard(0, 0x2b).to_vec())));
        let expected = if cfg!(windows) { config::keyboard(0, 0x68) } else { config::keyboard(1, 0x1e) };
        assert!(binding_writes.contains(&(0x40, expected.to_vec())));
    }

    #[test]
    fn dpi_button_actions_follow_stages_clamp_wrap_and_restore_default() {
        let mut mouse = Mouse::default();
        let mut c = Controller::with_router(FakeRouter::default());
        let mut settings = Controls {
            enabled: true,
            ..Default::default()
        };
        for (id, action) in [
            (0x40, "dpi_up"),
            (0x41, "dpi_down"),
            (0x42, "dpi_cycle"),
            (0x43, "dpi_default"),
        ] {
            settings.profiles[0].buttons.insert(id, special(action));
        }
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert!(c.active(), "{:?}", c.error);
        for (key, dpi, stage) in [
            (KeyCode::F13, 3200, 4),
            (KeyCode::F14, 1600, 3),
            (KeyCode::F14, 800, 2),
            (KeyCode::F14, 400, 1),
            (KeyCode::F14, 400, 1),
            (KeyCode::F13, 800, 2),
            (KeyCode::F16, 1600, 3),
            (KeyCode::F15, 3200, 4),
            (KeyCode::F15, 6400, 5),
            (KeyCode::F13, 6400, 5),
            (KeyCode::F15, 400, 1),
            (KeyCode::F16, 1600, 3),
        ] {
            c.tx.send(Observed::Key(key, true)).unwrap();
            c.tx.send(Observed::Key(key, false)).unwrap();
            c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
            assert!(c.active(), "{:?}", c.error);
            assert_eq!(mouse.dpi, [dpi; 2]);
            assert_eq!(c.dpi, Some(dpi));
            assert_eq!(mouse.table[10], stage);
        }
    }
    #[test]
    fn unconfirmed_dpi_button_write_pauses_and_restores_original_controls() {
        let mut mouse = Mouse::default();
        let mut c = Controller::with_router(FakeRouter::default());
        let mut settings = Controls {
            enabled: true,
            ..Default::default()
        };
        settings.profiles[0].buttons.insert(0x40, special("dpi_up"));
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        c.tx.send(Observed::Key(KeyCode::F13, true)).unwrap();
        c.tick(
            &mut |r| {
                let mut reply = mouse.call(r)?;
                if r[7..9] == [4, 0x85] {
                    reply[10..14].copy_from_slice(&[0x19, 0, 0x19, 0]);
                }
                Ok(reply)
            },
            &mut settings,
            None,
            false,
        );
        assert!(!c.active());
        assert_eq!(mouse.dpi, [800, 900]);
        assert!(
            c.error
                .as_deref()
                .unwrap()
                .contains("did not confirm 3200 DPI")
        );
    }
    #[test]
    fn mode_reset_precedes_dpi_apply_and_original_restoration() {
        let mut mouse = Mouse {
            resets_dpi_on_mode: true,
            ..Default::default()
        };
        let mut c = Controller::with_router(FakeRouter::default());
        let mut settings = Controls {
            enabled: true,
            ..Default::default()
        };
        settings.profiles[0].buttons.insert(0x40, key("C"));
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert!(c.active());
        assert_eq!(mouse.dpi, [1600, 1600]);
        assert_eq!(mouse.table[11], 5);
        assert!(mouse.mode_writes > 0);
        settings.enabled = false;
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert_eq!(mouse.dpi, [800, 900]);
        assert_eq!(mouse.table[11], 2);
    }
    #[test]
    fn dpi_only_edits_do_not_change_device_mode() {
        let mut mouse = Mouse {
            resets_dpi_on_mode: true,
            ..Default::default()
        };
        let mut c = Controller::with_router(FakeRouter::default());
        let mut settings = Controls {
            enabled: true,
            ..Default::default()
        };
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert!(c.active());
        assert_eq!(mouse.dpi, [1600, 1600]);
        settings.enabled = false;
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert_eq!(mouse.dpi, [800, 900]);
        assert_eq!(mouse.mode_writes, 0);
    }
    #[test]
    fn live_bindings_survive_reload_and_restore_after_held_shift() {
        let mut mouse = Mouse {
            resets_buttons_on_mode: true,
            ..Default::default()
        };
        let original = mouse.buttons[&0x40];
        let mut c = Controller::with_router(FakeRouter::default());
        let mut settings = Controls {
            enabled: true,
            ..Default::default()
        };
        settings.profiles[0]
            .buttons
            .insert(0x40, special("dpi_shift"));
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert!(c.active(), "{:?}", c.error);
        assert_eq!(mouse.buttons[&0x40], [2, 2, 0, 0x68, 0, 0, 0]);
        c.tx.send(Observed::Key(KeyCode::F13, true)).unwrap();
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert_eq!(mouse.dpi, [400, 400]);
        c.tx.send(Observed::Key(KeyCode::F13, false)).unwrap();
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert_eq!(mouse.dpi, [1600, 1600]);
        settings.enabled = false;
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert_eq!(mouse.buttons[&0x40], original);
    }
    fn special(s: &str) -> Option<config::Binding> {
        Some(config::Binding::Special { special: s.into() })
    }
    #[test]
    fn profiles_restore_omitted_bindings_and_release_original_settings() {
        let mut mouse = Mouse::default();
        let mut c = Controller::with_router(FakeRouter::default());
        let mut settings = Controls {
            enabled: true,
            ..Default::default()
        };
        settings.profiles[0].buttons.insert(0x40, key("Ctrl+C"));
        settings.profiles[0].polling = Some(1000);
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert!(c.active());
        assert_eq!(mouse.dpi, [1600, 1600]);
        assert_eq!(mouse.rate, 1);
        settings.profiles.push(Profile {
            id: "game".into(),
            name: "Game".into(),
            apps: vec!["game.exe".into()],
            dpi: vec![1200],
            default_stage: 0,
            ..Default::default()
        });
        c.tick(
            &mut |r| mouse.call(r),
            &mut settings,
            Some("GAME.EXE"),
            false,
        );
        assert_eq!(c.name().as_deref(), Some("Game"));
        assert_eq!(mouse.buttons[&0x40], [1, 1, 4, 0, 0, 0, 0]);
        assert_eq!(mouse.rate, 2);
        settings.enabled = false;
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert!(!c.active());
        assert_eq!(mouse.dpi, [800, 900]);
        assert_eq!(mouse.table[11], 2);
        assert!(!c.remap.active);
    }
    #[test]
    fn interrupted_apply_quiets_outputs_and_reconciles_on_the_next_attempt() {
        let mut mouse = Mouse::default();
        let original = mouse.buttons.clone();
        let mut c = Controller::with_router(FakeRouter::default());
        let mut settings = Controls {
            enabled: true,
            ..Default::default()
        };
        settings.profiles[0].buttons.insert(0x40, key("A"));
        settings.profiles[0].buttons.insert(0x41, key("B"));
        let mut offline = false;
        c.tick(
            &mut |r| {
                assert!(!offline, "no rollback writes through an unresponsive link");
                if r[7..9] == [2, 0x0c] && r[10] == 0x41 {
                    offline = true;
                    return Err("Naga USB timeout 02/0c send".into());
                }
                mouse.call(r)
            },
            &mut settings,
            None,
            false,
        );
        assert!(c.waiting_for_usb());
        assert!(!c.active());
        assert_ne!(mouse.buttons, original);
        c.tick(
            &mut |_| panic!("wait for the retry deadline"),
            &mut settings,
            None,
            false,
        );
        c.reconnect();
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert!(c.active());
        assert!(!c.waiting_for_usb());
        settings.enabled = false;
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert_eq!(mouse.buttons, original);
        assert_eq!(mouse.dpi, [800, 900]);
    }
    #[test]
    fn emergency_during_usb_backoff_survives_automatic_retry() {
        let mut mouse = Mouse::default();
        let mut c = Controller::with_router(FakeRouter::default());
        let mut settings = Controls {
            enabled: true,
            ..Default::default()
        };
        c.error = Some("Naga USB timeout".into());
        c.tx.send(Observed::Pause).unwrap();
        c.reconnect();
        c.tick(
            &mut |_| panic!("No automatic writes after emergency pause"),
            &mut settings,
            None,
            false,
        );
        assert!(!c.waiting_for_usb());
        assert!(!c.active());
        c.retry();
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert!(c.active());
    }
    #[test]
    fn failed_apply_rolls_back_and_requires_explicit_retry() {
        let mut mouse = Mouse {
            fail: Some((4, 6)),
            ..Default::default()
        };
        let mut c = Controller::with_router(FakeRouter::default());
        let mut settings = Controls {
            enabled: true,
            ..Default::default()
        };
        settings.profiles[0].buttons.insert(0x40, key("A"));
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert!(!c.active());
        assert!(c.error.as_deref().unwrap().contains("simulated"));
        assert_eq!(mouse.dpi, [800, 900]);
        assert_eq!(mouse.buttons[&0x40], [1, 1, 4, 0, 0, 0, 0]);
        assert!(!c.remap.active);
        let writes = mouse.writes;
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert_eq!(mouse.writes, writes);
        c.retry();
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert!(c.active());
        assert!(c.error.is_none());
    }
    #[test]
    fn shifts_release_on_keyup_reset_and_profile_changes() {
        let mut mouse = Mouse::default();
        let mut c = Controller::with_router(FakeRouter::default());
        let mut settings = Controls {
            enabled: true,
            ..Default::default()
        };
        settings.profiles[0]
            .buttons
            .insert(0x40, special("dpi_shift"));
        settings.profiles[0]
            .buttons
            .insert(0x41, special("dpi_cycle"));
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        c.tx.send(Observed::Key(KeyCode::F13, true)).unwrap();
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert_eq!(mouse.dpi, [400, 400]);
        c.tx.send(Observed::Key(KeyCode::F14, true)).unwrap();
        c.tx.send(Observed::Key(KeyCode::F14, true)).unwrap();
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert_eq!(c.stage, 3);
        assert_eq!(mouse.dpi, [400, 400]);
        c.tx.send(Observed::Key(KeyCode::F13, false)).unwrap();
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert_eq!(mouse.dpi, [3200, 3200]);
        c.tx.send(Observed::Key(KeyCode::F13, true)).unwrap();
        c.tx.send(Observed::Reset).unwrap();
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert_eq!(mouse.dpi, [3200, 3200]);
        c.tx.send(Observed::Key(KeyCode::F13, true)).unwrap();
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        settings.profiles[0].name = "Changed".into();
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert_eq!(mouse.dpi, [1600, 1600]);
        assert!(c.held.is_empty());
    }
    #[test]
    fn profile_button_selects_manual_profile_and_emergency_stays_paused() {
        let mut mouse = Mouse::default();
        let mut c = Controller::with_router(FakeRouter::default());
        let mut settings = Controls {
            enabled: true,
            ..Default::default()
        };
        settings.profiles[0]
            .buttons
            .insert(0x40, special("profile_next"));
        settings.profiles.push(Profile {
            id: "second".into(),
            name: "Second".into(),
            buttons: [(0x40, special("dpi_shift"))].into(),
            ..Default::default()
        });
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        c.tx.send(Observed::Key(KeyCode::F13, true)).unwrap();
        assert!(c.tick(&mut |r| mouse.call(r), &mut settings, None, false));
        assert!(!settings.automatic);
        assert_eq!(settings.selected_profile, "second");
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert_eq!(c.name().as_deref(), Some("Second"));
        c.remap.active = false;
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert!(!c.active());
        assert_eq!(mouse.dpi, [800, 900]);
        let writes = mouse.writes;
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert_eq!(mouse.writes, writes);
    }
    #[test]
    fn snapshot_read_failure_never_writes_and_synapse_restores_controls() {
        let mut mouse = Mouse {
            fail: Some((4, 0x86)),
            ..Default::default()
        };
        let mut c = Controller::with_router(FakeRouter::default());
        let mut settings = Controls {
            enabled: true,
            ..Default::default()
        };
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert_eq!(mouse.writes, 0);
        assert!(!c.active());
        c.retry();
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert!(c.active());
        c.tick(&mut |r| mouse.call(r), &mut settings, None, true);
        assert!(!c.active());
        assert_eq!(mouse.dpi, [800, 900]);
    }
    #[test]
    fn failed_new_snapshot_stops_old_profile_and_emergency_survives_focus_changes() {
        let mut mouse = Mouse::default();
        let mut c = Controller::with_router(FakeRouter::default());
        let mut settings = Controls {
            enabled: true,
            ..Default::default()
        };
        settings.profiles[0]
            .buttons
            .insert(0x40, special("dpi_shift"));
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        settings.profiles[0].buttons.insert(0x41, key("B"));
        mouse.fail = Some((2, 0x8c));
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert!(!c.active());
        assert!(!c.remap.active);
        assert_eq!(mouse.dpi, [800, 900]);
        c.retry();
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        c.remap.active = false;
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        settings.profiles.push(Profile {
            id: "game".into(),
            apps: vec!["game.exe".into()],
            ..Default::default()
        });
        c.reconnect();
        let writes = mouse.writes;
        c.tick(
            &mut |r| mouse.call(r),
            &mut settings,
            Some("game.exe"),
            false,
        );
        assert_eq!(mouse.writes, writes);
        assert!(!c.active());
    }
    #[test]
    fn temporary_shift_restores_native_dpi_changes_and_unknown_plate_never_writes() {
        let mut mouse = Mouse::default();
        let mut c = Controller::with_router(FakeRouter::default());
        let mut settings = Controls {
            enabled: true,
            ..Default::default()
        };
        c.plate = 0;
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert_eq!(mouse.writes, 0);
        settings.plate = 3;
        settings.profiles[0]
            .buttons
            .insert(0x40, special("dpi_shift"));
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        mouse.dpi = [2400, 2400];
        c.tx.send(Observed::Key(KeyCode::F13, true)).unwrap();
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert_eq!(mouse.dpi, [400, 400]);
        c.tx.send(Observed::Key(KeyCode::F13, false)).unwrap();
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert_eq!(mouse.dpi, [2400, 2400]);
        mouse.dpi = [3200, 3200];
        c.refresh_dpi(&mut |r| mouse.call(r));
        assert_eq!(c.dpi, Some(3200));
        assert_eq!(c.stage, 3);
    }
    #[test]
    fn native_dpi_notifications_survive_stale_polling_and_drive_shift_restore() {
        let mut mouse = Mouse::default();
        let mut c = Controller::with_router(FakeRouter::default());
        let mut settings = Controls {
            enabled: true,
            ..Default::default()
        };
        settings.profiles[0].default_stage = 4;
        settings.profiles[0]
            .buttons
            .insert(0x40, special("dpi_shift"));
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert_eq!(c.dpi, Some(6400));

        // The real failure: native cycling changes the sensor to 400, but
        // feature 04/85 still echoes our previous 6400-DPI software write.
        c.observe_dpi([400, 400]);
        c.refresh_dpi(&mut |r| mouse.call(r));
        assert_eq!(c.dpi, Some(400));
        assert_eq!(c.stage, 0);
        assert_eq!(mouse.dpi, [6400, 6400]);
        c.observe_dpi([800, 800]);
        c.tx.send(Observed::Key(KeyCode::F13, true)).unwrap();
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        c.observe_dpi([400, 400]); // our temporary shift's device echo
        c.refresh_dpi(&mut |r| mouse.call(r));
        assert_eq!(c.base_dpi, 800);
        c.tx.send(Observed::Key(KeyCode::F13, false)).unwrap();
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert_eq!(mouse.dpi, [800, 800]);
        assert_eq!(c.dpi, Some(800));

        // Saving a new default remains authoritative without an input echo.
        settings.profiles[0].default_stage = 2;
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert_eq!(c.dpi, Some(1600));
        settings.enabled = false;
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        c.observe_dpi([400, 400]);
        assert_eq!(c.dpi, None);
        assert!(!c.dpi_announced);
    }
    #[test]
    fn emergency_pauses_native_only_assignments_too() {
        let mut mouse = Mouse::default();
        let mut c = Controller::with_router(FakeRouter::default());
        let mut settings = Controls {
            enabled: true,
            ..Default::default()
        };
        settings.profiles[0].buttons.insert(0x40, key("C"));
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert!(!c.host_actions);
        c.tx.send(Observed::Pause).unwrap();
        c.tick(&mut |r| mouse.call(r), &mut settings, None, false);
        assert!(!c.active());
        assert_eq!(mouse.dpi, [800, 900]);
        assert_eq!(mouse.buttons[&0x40], [1, 1, 4, 0, 0, 0, 0]);
    }
    #[test]
    fn restoration_attempts_every_field_and_retains_snapshot_on_failure() {
        let mut s = Snapshot {
            dpi: Some([800, 900]),
            polling: Some(500),
            buttons: [(0x40, [2, 2, 0, 4, 0, 0, 0])].into(),
            ..Default::default()
        };
        let mut calls = Vec::new();
        assert!(
            s.restore(&mut |r| {
                calls.push((r[7], r[8]));
                if r[8] == 0x0c {
                    Err("offline".into())
                } else {
                    Ok(r)
                }
            })
            .is_err()
        );
        assert!(calls.contains(&(4, 5)));
        assert!(calls.contains(&(0, 5)));
        assert!(s.dpi.is_some());
        s.restore(&mut |r| Ok(r)).unwrap();
        assert!(s.dpi.is_none());
        assert!(s.buttons.is_empty());
    }
}
