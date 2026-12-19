//! Application-wide selection and atomic storage of each game's device settings.
use crate::{
    keyboard::KeyboardSettings,
    microphone,
    razer::{
        self,
        config::{Controls, Profile},
    },
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::BTreeMap,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, RwLock},
};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Links {
    pub g13: Option<String>,
    pub mouse: Option<NamedProfile>,
    pub headset: Option<NamedProfile>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NamedProfile {
    pub index: usize,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub id: String,
    pub name: String,
    pub apps: Vec<String>,
    pub links: Links,
    pub manual: bool,
    pub is_default: bool,
    pub generation: u64,
}
impl Target {
    pub fn returning_to_default(&self, previous: &Self) -> bool {
        self.is_default && self.id != previous.id && self.generation == previous.generation
    }

    // Mouse and EQ profiles may have duplicate or empty names. A matching slot
    // disambiguates them, while the saved name survives a reorder.
    pub fn linked_index<'a>(
        &self,
        link: Option<&NamedProfile>,
        choices: impl Iterator<Item = (&'a str, &'a [String])> + Clone,
    ) -> Option<usize> {
        let mut choices = choices;
        if let Some(link) = link {
            if choices
                .clone()
                .nth(link.index)
                .is_some_and(|(n, _)| n == link.name)
            {
                return Some(link.index);
            }
            if let Some(index) = choices.clone().position(|(n, _)| n == link.name) {
                return Some(index);
            }
        }
        choices
            .clone()
            .position(|(name, _)| name.eq_ignore_ascii_case(&self.name))
            .or_else(|| {
                choices.position(|(_, apps)| {
                    apps.iter()
                        .any(|a| self.apps.iter().any(|e| e.eq_ignore_ascii_case(a)))
                })
            })
    }
}

impl From<&Profile> for Target {
    fn from(p: &Profile) -> Self {
        Self {
            id: p.id.clone(),
            name: p.name.clone(),
            apps: p.apps.clone(),
            links: p.links.clone(),
            manual: false,
            is_default: false,
            generation: 0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NagaLighting {
    pub enabled: bool,
    pub brightness: u8,
    pub colors: BTreeMap<u8, String>,
}
impl From<&razer::Settings> for NagaLighting {
    fn from(s: &razer::Settings) -> Self {
        Self {
            enabled: s.enabled,
            brightness: s.brightness,
            colors: s.colors.clone(),
        }
    }
}
impl NagaLighting {
    pub fn apply(&self, s: &mut razer::Settings) {
        s.enabled = self.enabled;
        s.brightness = self.brightness;
        s.colors.clone_from(&self.colors);
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Devices {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pedal: Option<crate::footswitch::Assignment>,
    pub keyboard: KeyboardSettings,
    pub yeti: microphone::Settings,
    pub naga: NagaLighting,
}
impl Devices {
    fn validate(&self) -> Result<(), String> {
        if let Some(binding) = &self.pedal {
            binding.record()?;
        }
        self.keyboard.validate()?;
        self.yeti.validate()?;
        let mut s = razer::Settings::default();
        self.naga.apply(&mut s);
        s.validate()
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Library {
    controls: Controls,
    baseline: Devices,
    #[serde(default)]
    devices: BTreeMap<String, Devices>,
}
impl Library {
    pub fn migrated(
        naga: razer::Settings,
        keyboard: KeyboardSettings,
        yeti: microphone::Settings,
    ) -> Self {
        let baseline = Devices {
            pedal: None,
            keyboard,
            yeti,
            naga: (&naga).into(),
        };
        Self {
            controls: naga.controls,
            baseline,
            devices: BTreeMap::new(),
        }
    }
    pub fn validate(&self) -> Result<(), String> {
        self.controls.validate()?;
        self.baseline.validate()?;
        for (id, devices) in &self.devices {
            if !self.controls.profiles.iter().any(|p| &p.id == id) {
                return Err(format!("Unknown app profile {id}"));
            }
            devices.validate()?;
        }
        Ok(())
    }
    fn devices(&self, id: &str) -> &Devices {
        self.devices.get(id).unwrap_or(&self.baseline)
    }
}
fn read<T: DeserializeOwned>(dir: Option<&Path>, name: &str) -> Result<Option<T>, String> {
    let Some(path) = dir.map(|d| d.join(name)) else {
        return Ok(None);
    };
    match fs::read_to_string(&path) {
        Ok(s) => serde_json::from_str(s.trim_start_matches('\u{feff}'))
            .map(Some)
            .map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}
struct Route {
    profiles: Vec<Arc<Target>>,
    automatic: bool,
    fallback: usize,
    exe: Option<String>,
    active: usize,
}
impl Route {
    fn new(c: &Controls, exe: Option<String>, generation: u64) -> Self {
        let active = c.choose(exe.as_deref());
        Self {
            profiles: c
                .profiles
                .iter()
                .map(|p| {
                    Arc::new(Target {
                        manual: !c.automatic,
                        is_default: p.id == c.default_profile,
                        generation,
                        ..Target::from(p)
                    })
                })
                .collect(),
            automatic: c.automatic,
            fallback: c.choose(None),
            exe,
            active,
        }
    }
    fn focus(&mut self, exe: Option<&str>) {
        if self.exe.as_deref() == exe {
            return;
        }
        self.active = self
            .automatic
            .then(|| {
                exe.and_then(|e| {
                    self.profiles
                        .iter()
                        .position(|p| p.apps.iter().any(|a| a.eq_ignore_ascii_case(e)))
                })
            })
            .flatten()
            .unwrap_or(self.fallback);
        self.exe = exe.map(str::to_owned);
    }
}

#[derive(Serialize)]
pub struct Snapshot {
    pub controls: Controls,
    pub active: String,
    pub revision: u64,
}
pub struct Shared {
    revision: std::sync::atomic::AtomicU64,
    path: Option<PathBuf>,
    library: Mutex<Library>,
    route: RwLock<Route>,
}
impl Shared {
    pub fn open(dir: Option<&Path>) -> Result<Arc<Self>, String> {
        let library = match read::<Library>(dir, "app-profiles.json")? {
            Some(library) => library,
            None => {
                let naga: razer::Settings = read(dir, "razer.json")?.unwrap_or_default();
                Library::migrated(
                    naga,
                    read(dir, "g915.json")?.unwrap_or_default(),
                    read(dir, "microphone.json")?.unwrap_or_default(),
                )
            }
        };
        library.validate()?;
        let route = RwLock::new(Route::new(&library.controls, None, 0));
        Ok(Arc::new(Self {
            revision: Default::default(),
            path: dir.map(|d| d.join("app-profiles.json")),
            library: Mutex::new(library),
            route,
        }))
    }
    pub fn target(&self) -> Arc<Target> {
        let r = self.route.read().unwrap();
        r.profiles[r.active].clone()
    }
    pub fn focus(&self, exe: Option<&str>) {
        self.route.write().unwrap().focus(exe);
    }
    pub fn revision(&self) -> u64 {
        self.revision.load(std::sync::atomic::Ordering::Acquire)
    }
    pub fn snapshot(&self) -> Snapshot {
        let library = self.library.lock().unwrap();
        Snapshot {
            controls: library.controls.clone(),
            active: self.target().id.clone(),
            revision: self.revision(),
        }
    }
    pub fn devices(&self, id: &str) -> Devices {
        self.library.lock().unwrap().devices(id).clone()
    }
    fn write(&self, library: &Library) -> Result<(), String> {
        let path = self.path.as_ref().ok_or("No configuration directory")?;
        fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
        let temp = path.with_extension("json.tmp");
        fs::write(
            &temp,
            serde_json::to_vec_pretty(library).map_err(|e| e.to_string())?,
        )
        .and_then(|()| fs::rename(&temp, path))
        .map_err(|e| format!("{}: {e}", path.display()))
    }
    pub fn save_controls(
        &self,
        controls: &Controls,
        copies: &BTreeMap<String, String>,
        expected: u64,
    ) -> Result<(), String> {
        controls.validate()?;
        let mut lib = self.library.lock().unwrap();
        if self.revision() != expected {
            return Err("App profiles changed in another window or on the mouse. Discard these edits to load the saved profiles.".into());
        }
        let mut next = lib.clone();
        for p in &controls.profiles {
            if !lib.controls.profiles.iter().any(|prev| prev.id == p.id)
                && let Some(source) = copies.get(&p.id)
            {
                next.devices
                    .insert(p.id.clone(), lib.devices(source).clone());
            }
        }
        next.devices
            .retain(|id, _| controls.profiles.iter().any(|p| &p.id == id));
        next.controls = controls.clone();
        self.commit_catalog(&mut lib, next, false)
    }

    pub fn restore(&self, library: Library) -> Result<(), String> {
        library.validate()?;
        let mut lib = self.library.lock().unwrap();
        self.commit_catalog(&mut lib, library, true)
    }

    fn commit_catalog(
        &self,
        current: &mut Library,
        next: Library,
        restore: bool,
    ) -> Result<(), String> {
        self.write(&next)?;
        *current = next;
        let mut r = self.route.write().unwrap();
        let generation = r.profiles[r.active].generation + u64::from(restore);
        *r = Route::new(&current.controls, r.exe.take(), generation);
        self.revision
            .fetch_add(1, std::sync::atomic::Ordering::Release);
        Ok(())
    }
    pub fn save_device(&self, id: &str, edit: impl FnOnce(&mut Devices)) -> Result<(), String> {
        let mut lib = self.library.lock().unwrap();
        if self.target().id != id || !lib.controls.profiles.iter().any(|p| p.id == id) {
            return Err(
                "The active app profile changed. Return to the profile you were editing to save."
                    .into(),
            );
        }
        let mut next = lib.clone();
        let slot = next
            .devices
            .entry(id.into())
            .or_insert_with(|| lib.baseline.clone());
        edit(slot);
        self.write(&next)?;
        *lib = next;
        Ok(())
    }
}

#[cfg(test)]
mod route_tests {
    use super::*;

    #[test]
    fn only_a_real_return_to_the_configured_default_restores_num_lock() {
        let controls = Controls {
            default_profile: "desktop".into(),
            profiles: vec![
                Profile { apps: vec!["game.exe".into()], ..Default::default() },
                Profile { id: "desktop".into(), ..Default::default() },
            ],
            ..Default::default()
        };
        let mut route = Route::new(&controls, None, 0);
        let desktop = route.profiles[route.active].clone();
        assert!(!desktop.returning_to_default(&desktop));
        route.focus(Some("GAME.EXE"));
        let game = route.profiles[route.active].clone();
        assert!(!game.returning_to_default(&desktop));
        route.focus(None);
        assert!(route.profiles[route.active].returning_to_default(&game));
        let mut manual = Controls { automatic: false, ..controls };
        let selected = Route::new(&manual, None, 0);
        assert!(!selected.profiles[selected.active].is_default);
        manual.selected_profile = "desktop".into();
        let back = Route::new(&manual, None, 0);
        assert!(back.profiles[back.active].returning_to_default(&game));
        assert!(!back.profiles[back.active].returning_to_default(&desktop));
        let restored = Route::new(&manual, None, 1);
        assert!(!restored.profiles[restored.active].returning_to_default(&game));
    }
}
