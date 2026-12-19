//! Saved PC profiles; protocol bytes and Windows hooks live elsewhere.
use crate::{
    engine::action::Action,
    keycode::{HidUsage, KeyChord, KeyCode, MouseButton},
    profiles::format::{ActionDto, MacroDto},
};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const TRIGGERS: [KeyCode; 12] = [
    KeyCode::F13,
    KeyCode::F14,
    KeyCode::F15,
    KeyCode::F16,
    KeyCode::F17,
    KeyCode::F18,
    KeyCode::F19,
    KeyCode::F20,
    KeyCode::F21,
    KeyCode::F22,
    KeyCode::F23,
    KeyCode::F24,
];
// Earlier previews exposed this slot, but the Naga V2 Pro rejects its binding
// query. Keep recognizing it in old recovery journals without creating new
// overrides for it.
pub const SCROLL_MODE_BUTTON: u8 = 0x6a;
pub const TOP_BUTTONS: [u8; 8] = [1, 2, 3, 9, 10, 0x34, 0x35, 0x60];
pub fn valid_button(id: u8) -> bool {
    id == SCROLL_MODE_BUTTON
        || TOP_BUTTONS.contains(&id)
        || (0x40..=0x4b).contains(&id)
        || (0x50..=0x55).contains(&id)
}
pub fn on_plate(id: u8, plate: u8) -> bool {
    TOP_BUTTONS.contains(&id)
        || match plate {
            1 => (0x4a..=0x4b).contains(&id),
            4 => (0x50..=0x55).contains(&id),
            _ => (0x40..=0x4b).contains(&id),
        }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Binding {
    Special { special: String },
    Action(ActionDto),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Profile {
    pub id: String,
    pub name: String,
    /// Preferred shared game-command catalog entry; input behavior stays in buttons/macros.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_catalog_id: Option<String>,
    pub links: crate::profiles::shared::Links,
    pub apps: Vec<String>,
    pub dpi: Vec<u16>,
    pub default_stage: usize,
    pub shift_dpi: u16,
    pub polling: Option<u16>,
    /// Missing = leave original function. Null = disable this button.
    #[serde(deserialize_with = "read_button_overrides")]
    pub buttons: BTreeMap<u8, Option<Binding>>,
    pub macros: IndexMap<String, MacroDto>,
}

fn read_button_overrides<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<u8, Option<Binding>>, D::Error> {
    let mut buttons = BTreeMap::<u8, Option<Binding>>::deserialize(deserializer)?;
    // Loading a file, importing a backup or receiving an older client's save
    // must not let a legacy scroll-mode override block the rest of a profile.
    // This concerns requested overrides only, never stored recovery originals.
    buttons.remove(&SCROLL_MODE_BUTTON);
    Ok(buttons)
}
impl Default for Profile {
    fn default() -> Self {
        Self {
            id: "default".into(),
            name: "Default".into(),
            game_catalog_id: None,
            links: Default::default(),
            apps: Vec::new(),
            dpi: vec![400, 800, 1600, 3200, 6400],
            default_stage: 2,
            shift_dpi: 400,
            polling: None,
            buttons: BTreeMap::new(),
            macros: IndexMap::new(),
        }
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Controls {
    pub enabled: bool,
    pub automatic: bool,
    pub default_profile: String,
    pub selected_profile: String,
    /// 0 = detected; 1/3/4 = 2/12/6-button plate override.
    pub plate: u8,
    pub profiles: Vec<Profile>,
}
impl Default for Controls {
    fn default() -> Self {
        Self {
            enabled: false,
            automatic: true,
            default_profile: "default".into(),
            selected_profile: "default".into(),
            plate: 0,
            profiles: vec![Profile::default()],
        }
    }
}
impl Controls {
    pub fn validate(&self) -> Result<(), String> {
        if self.profiles.is_empty() || self.profiles.len() > 32 {
            return Err("Keep between 1 and 32 app profiles".into());
        }
        if ![0, 1, 3, 4].contains(&self.plate) {
            return Err("Unknown Naga side plate".into());
        }
        let mut ids = BTreeSet::new();
        for p in &self.profiles {
            if p.id.is_empty()
                || p.id.len() > 64
                || !p
                    .id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
                || !ids.insert(&p.id)
            {
                return Err("Naga profile IDs must be unique".into());
            }
            if p.name.trim().is_empty() || p.name.len() > 100 {
                return Err("Enter a profile name (up to 100 characters)".into());
            }
            if p.game_catalog_id.as_ref().is_some_and(|id| {
                id.trim().is_empty() || id.len() > 512 || id.chars().any(char::is_control)
            }) {
                return Err("Invalid Naga game-library reference".into());
            }
            if p.apps.len() > 64
                || p.apps
                    .iter()
                    .any(|a| a.trim().is_empty() || a.len() > 260 || a.contains(['/', '\\']))
            {
                return Err(
                    "Use executable names such as game.exe for profile applications".into(),
                );
            }
            if !(1..=5).contains(&p.dpi.len())
                || p.default_stage >= p.dpi.len()
                || p.dpi
                    .iter()
                    .chain(std::iter::once(&p.shift_dpi))
                    .any(|d| !(100..=30000).contains(d))
            {
                return Err(
                    "Choose 1–5 DPI stages between 100 and 30000 and a valid default stage".into(),
                );
            }
            if p.polling
                .is_some_and(|rate| ![125, 500, 1000].contains(&rate))
            {
                return Err("Naga polling rate must be 125, 500 or 1000 Hz".into());
            }
            if p.macros.len() > 128 || p.macros.values().any(|m| m.steps.len() > 4096) {
                return Err("Too many Naga macros or steps".into());
            }
            if p.buttons.keys().any(|b| !valid_button(*b)) {
                return Err("Unknown Naga button".into());
            }
            // Keep a usable primary click without relying on a side plate being attached.
            if p.buttons.get(&1).is_some_and(|b| !matches!(b, Some(Binding::Action(ActionDto::Mouse { mouse })) if mouse=="Left")) { return Err("Keep the primary left-click button assigned to Left".into()); }
            for plate in [1, 3, 4] {
                plan(p, plate)?;
            }
        }
        if !ids.contains(&self.default_profile) || !ids.contains(&self.selected_profile) {
            return Err("Select existing default and manual profiles".into());
        }
        Ok(())
    }
    pub fn choose(&self, exe: Option<&str>) -> usize {
        let id = if self.automatic {
            &self.default_profile
        } else {
            &self.selected_profile
        };
        if self.automatic
            && let Some(exe) = exe
            && let Some(index) = self
                .profiles
                .iter()
                .position(|p| p.apps.iter().any(|a| a.eq_ignore_ascii_case(exe)))
        {
            return index;
        }
        self.profiles.iter().position(|p| &p.id == id).unwrap_or(0)
    }
}

/// Firmware action record: category, payload length, up to five data bytes.
pub type Record = [u8; 7];
pub fn keyboard(modifiers: u8, usage: u8) -> Record {
    [2, 2, modifiers, usage, 0, 0, 0]
}
fn native(binding: &Option<Binding>) -> Option<Record> {
    match binding {
        None => Some([0; 7]),
        Some(Binding::Action(
            ActionDto::Chord(text) | ActionDto::GameCommand { keys: text, .. },
        )) => {
            let chord = KeyChord::parse(text)?;
            let mut mods = 0;
            let mut usage = None;
            for key in chord.keys() {
                match key.hid() {
                    HidUsage::Modifier(bit) => mods |= bit,
                    HidUsage::Key(k) if usage.is_none() => usage = Some(k),
                    _ => return None,
                }
            }
            // Reserved keys may only be generated by our host routing plan.
            if usage.is_some_and(|u| (0x68..=0x73).contains(&u)) {
                return None;
            }
            Some(keyboard(mods, usage.unwrap_or(0)))
        }
        Some(Binding::Action(ActionDto::Mouse { mouse })) => Some([
            1,
            1,
            match MouseButton::parse(mouse)? {
                MouseButton::Left => 1,
                MouseButton::Right => 2,
                MouseButton::Middle => 3,
                MouseButton::Back => 4,
                MouseButton::Forward => 5,
            },
            0,
            0,
            0,
            0,
        ]),
        _ => None,
    }
}
pub struct Plan {
    pub records: BTreeMap<u8, Record>,
    pub assignments: crate::remap::Assignments,
    pub specials: BTreeMap<KeyCode, String>,
    pub sources: BTreeMap<KeyCode, u8>,
}

impl Plan {
    /// Keep the verified trigger table when returning to the stock number row.
    /// Only accept exact, unmodified originals for the corresponding 12-key
    /// slots. A different plate, native macro, disabled button or trigger
    /// collision must still go through the normal hardware transaction.
    pub(super) fn reuse_buttons(
        &mut self,
        plate: u8,
        live: &BTreeMap<u8, Record>,
        originals: &BTreeMap<u8, Record>,
    ) -> bool {
        if self.records.iter().any(|(id, r)| live.get(id) != Some(r)) {
            return false;
        }
        let mut stock = Vec::new();
        for (&id, &record) in live {
            if self.records.contains_key(&id) {
                continue;
            }
            if !cfg!(windows) || plate != 3 || !(0x40..=0x4b).contains(&id) {
                return false;
            }
            let usage = match id {
                0x4a => 0x2d,
                0x4b => 0x2e,
                _ => 0x1e + (id - 0x40),
            };
            if originals.get(&id) != Some(&keyboard(0, usage)) {
                return false;
            }
            let Some(key) = KeyCode::ALL.iter().copied()
                .find(|k| matches!(k.hid(), HidUsage::Key(u) if u == usage))
            else { return false };
            let Some(trigger) = TRIGGERS.into_iter()
                .find(|k| matches!(k.hid(), HidUsage::Key(u) if record == keyboard(0, u)))
            else { return false };
            if self.assignments.contains_key(&trigger) {
                return false;
            }
            stock.push((id, trigger, key));
        }
        // Nothing in the new plan changes until every slot has matched.
        for (id, trigger, key) in stock {
            self.records.insert(id, live[&id]);
            self.sources.insert(trigger, id);
            self.assignments.insert(trigger, Action::Key(KeyChord::single(key)));
        }
        true
    }

    fn route_button(&mut self, id: u8, action: Action) -> Option<KeyCode> {
        let key = *TRIGGERS.get(self.assignments.len())?;
        let HidUsage::Key(usage) = key.hid() else { unreachable!() };
        self.records.insert(id, keyboard(0, usage));
        self.sources.insert(key, id);
        self.assignments.insert(key, action);
        Some(key)
    }
}

pub fn plan(profile: &Profile, plate: u8) -> Result<Plan, String> {
    let macros = profile
        .macros
        .iter()
        .map(|(name, m)| {
            Ok((
                name.clone(),
                std::sync::Arc::new(
                    crate::profiles::format::macro_from_dto(name, m).map_err(|e| e.to_string())?,
                ),
            ))
        })
        .collect::<Result<IndexMap<_, _>, String>>()?;
    let mut p = Plan {
        records: BTreeMap::new(),
        assignments: BTreeMap::new(),
        specials: BTreeMap::new(),
        sources: BTreeMap::new(),
    };
    let mut side_shortcuts = Vec::new();
    for (&id, binding) in &profile.buttons {
        // Defend against profiles constructed in memory as well as old files.
        if id == SCROLL_MODE_BUTTON {
            continue;
        }
        let action = match binding {
            Some(Binding::Action(dto)) => {
                let a = crate::profiles::format::parse_action(dto, &macros)?;
                if matches!(a, Action::Pad(_) | Action::TapDance(_)) {
                    return Err(
                        "Naga buttons support keys, mouse actions, macros and lighting actions"
                            .into(),
                    );
                }
                a
            }
            Some(Binding::Special { special }) => {
                if ![
                    "dpi_up",
                    "dpi_down",
                    "dpi_cycle",
                    "dpi_default",
                    "dpi_shift",
                    "profile_next",
                    "profile_previous",
                ]
                .contains(&special.as_str())
                {
                    return Err(format!("Unknown Naga action: {special}"));
                }
                Action::None
            }
            None => Action::None,
        };
        if !on_plate(id, plate) {
            continue;
        }
        if let Some(record) = native(binding) {
            p.records.insert(id, record);
            // A native modifier report can outlive the thumb button. Use a
            // modifier-free trigger so the player owns both edges of the chord.
            if cfg!(windows) && !TOP_BUTTONS.contains(&id)
                && record[0] == 2 && record[2] != 0 && record[3] != 0
            {
                side_shortcuts.push((id, action));
            }
            continue;
        }
        let key = p.route_button(id, action).ok_or(
            "A Naga profile supports at most 12 software actions per side plate; simple keys and mouse buttons do not use this limit"
        )?;
        if let Some(Binding::Special { special }) = binding {
            p.specials.insert(key, special.clone());
        }
    }
    // Macros and DPI/profile actions need their existing trigger numbers.
    // Preserve native bindings for any excess shortcuts in older full profiles.
    for (id, action) in side_shortcuts {
        if p.route_button(id, action).is_none() {
            break;
        }
    }
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    #[test]
    fn all_twelve_modified_side_keys_have_balanced_releases_in_windows() {
        use crate::platform::mock::{Injected, RecordingInjector};
        use std::sync::Arc;

        let mut profile = Profile::default();
        let keys = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "Minus", "Equal"];
        for (index, key) in keys.iter().enumerate() {
            profile.buttons.insert(
                0x40 + index as u8,
                Some(Binding::Action(ActionDto::Chord(format!("LeftCtrl+{key}")))),
            );
        }
        profile.buttons.insert(3, Some(Binding::Action(ActionDto::Chord("Tab".into()))));
        let plan = plan(&profile, 3).unwrap();
        assert_eq!(plan.records[&3], keyboard(0, 0x2b));
        let recorder = Arc::new(RecordingInjector::new());
        let mut player = crate::remap::Player::new(recorder.clone());
        player.configure(plan.assignments);
        for (index, trigger) in TRIGGERS.into_iter().enumerate() {
            assert_eq!(plan.records[&(0x40 + index as u8)], keyboard(0, 0x68 + index as u8));
            let number = KeyCode::parse(keys[index]).unwrap();
            player.event(trigger, true);
            player.event(trigger, false);
            assert_eq!(recorder.take(), [
                Injected::Key(KeyCode::LeftCtrl, true),
                Injected::Key(number, true),
                Injected::Key(number, false),
                Injected::Key(KeyCode::LeftCtrl, false),
            ]);
        }
        player.event(KeyCode::F14, true);
        player.configure(Default::default());
        assert_eq!(recorder.take().last(), Some(&Injected::Key(KeyCode::LeftCtrl, false)));
        // A full trigger pool still accepts existing profiles with a top macro.
        profile.buttons.insert(3, Some(Binding::Special { special: "dpi_up".into() }));
        let mixed = super::plan(&profile, 3).unwrap();
        assert_eq!(mixed.specials[&KeyCode::F13], "dpi_up");
        assert_eq!(mixed.assignments.len(), 12);
        assert_eq!(mixed.records[&0x4b], keyboard(1, 0x2e));
    }

    #[test]
    fn legacy_scroll_mode_overrides_do_not_disable_valid_mappings() {
        // Older files/backup imports and IPC saves can contain any binding here.
        for binding in [
            serde_json::Value::Null,
            serde_json::json!("F1"),
            serde_json::json!({"special":"dpi_up"}),
            serde_json::json!({"macro":"unused old macro"}),
        ] {
            let mut value = serde_json::to_value(Controls::default()).unwrap();
            let profile = &mut value["profiles"][0];
            profile["buttons"] = serde_json::json!({"3":"Tab","64":"LeftCtrl+1","106":binding});
            profile["dpi"] = serde_json::json!([1600, 3200, 6400]);
            profile["default_stage"] = serde_json::json!(2);
            let mut wow = profile.clone();
            wow["id"] = serde_json::json!("wow");
            wow["name"] = serde_json::json!("WOW");
            value["profiles"].as_array_mut().unwrap().push(wow);
            let controls: Controls = serde_json::from_value(value).unwrap();
            controls.validate().unwrap();
            for profile in &controls.profiles {
                assert_eq!(profile.dpi, [1600, 3200, 6400]);
                assert_eq!(profile.default_stage, 2);
                assert_eq!(profile.buttons.len(), 2);
                for plate in [1, 3, 4] {
                    let plan = plan(profile, plate).unwrap();
                    assert_eq!(plan.records[&3], keyboard(0, 0x2b));
                    assert!(!plan.records.contains_key(&SCROLL_MODE_BUTTON));
                }
                let side = plan(profile, 3).unwrap().records[&0x40];
                assert_eq!(side, if cfg!(windows) { keyboard(0, 0x68) } else { keyboard(1, 0x1e) });
            }
            let saved = serde_json::to_value(&controls).unwrap();
            assert!(
                saved["profiles"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|profile| profile["buttons"].get("106").is_none())
            );
        }
        // Recovery originals remain valid even though new overrides are excluded.
        assert!(valid_button(SCROLL_MODE_BUTTON));
        assert!(!on_plate(SCROLL_MODE_BUTTON, 3));
    }

    #[test]
    fn game_library_links_round_trip_without_breaking_older_profiles() {
        let old: Profile = serde_json::from_str(r#"{"id":"old","name":"Old"}"#).unwrap();
        assert!(old.game_catalog_id.is_none());
        assert!(
            !serde_json::to_string(&old)
                .unwrap()
                .contains("game_catalog_id")
        );
        let mut c = Controls::default();
        c.profiles[0].game_catalog_id = Some("ghub-stock:wow".into());
        let saved = serde_json::to_string(&c).unwrap();
        let restored: Controls = serde_json::from_str(&saved).unwrap();
        restored.validate().unwrap();
        assert_eq!(
            restored.profiles[0].game_catalog_id.as_deref(),
            Some("ghub-stock:wow")
        );
        for invalid in [String::new(), "x".repeat(513), "game\nother".into()] {
            c.profiles[0].game_catalog_id = Some(invalid);
            assert!(c.validate().is_err());
        }
    }
    #[test]
    fn named_game_commands_preserve_the_chord_without_a_custom_macro() {
        let mut p = Profile {
            game_catalog_id: Some("ghub-stock:wow".into()),
            ..Default::default()
        };
        p.buttons.insert(
            0x40,
            Some(Binding::Action(ActionDto::GameCommand {
                command: "Pet Attack".into(),
                keys: "RightCtrl+1".into(),
            })),
        );
        let saved = serde_json::to_string(&p).unwrap();
        let restored: Profile = serde_json::from_str(&saved).unwrap();
        let bindings = plan(&restored, 3).unwrap();
        assert_eq!(native(&restored.buttons[&0x40]), Some(keyboard(0x10, 0x1e)));
        if cfg!(windows) {
            assert_eq!(bindings.records[&0x40], keyboard(0, 0x68));
            assert!(matches!(&bindings.assignments[&KeyCode::F13], Action::Key(k) if k.to_string() == "RightCtrl+1"));
        } else {
            assert!(bindings.assignments.is_empty());
        }
        assert!(restored.macros.is_empty());
        assert!(saved.contains("Pet Attack"));
    }
    #[test]
    fn windows_and_browser_shortcuts_keep_their_native_fallback() {
        let mut profile = Profile::default();
        for (name, keys, modifier, usage) in [
            ("Back", "LeftAlt+Left", 4, 0x50), ("Forward", "LeftAlt+Right", 4, 0x4f),
            ("Copy", "LeftCtrl+C", 1, 0x06), ("Paste", "LeftCtrl+V", 1, 0x19),
            ("Undo", "LeftCtrl+Z", 1, 0x1d), ("Redo", "LeftCtrl+Y", 1, 0x1c),
            ("Delete", "Delete", 0, 0x4c), ("Reopen closed tab", "LeftCtrl+LeftShift+T", 3, 0x17),
        ] {
            profile.buttons.insert(0x40, Some(Binding::Action(ActionDto::GameCommand {
                command: name.into(), keys: keys.into(),
            })));
            assert_eq!(native(&profile.buttons[&0x40]), Some(keyboard(modifier, usage)), "{name}");
            let result = plan(&profile, 3).unwrap();
            if cfg!(windows) && modifier != 0 {
                assert!(matches!(&result.assignments[&KeyCode::F13], Action::Key(k) if k.to_string() == keys));
            } else {
                assert_eq!(result.records[&0x40], keyboard(modifier, usage));
                assert!(result.assignments.is_empty());
            }
        }
    }
    #[test]
    fn validates_profiles_and_selects_app_or_manual() {
        let mut c = Controls::default();
        c.profiles.push(Profile {
            id: "game".into(),
            name: "Game".into(),
            apps: vec!["game.exe".into()],
            ..Default::default()
        });
        c.validate().unwrap();
        assert_eq!(c.choose(Some("GAME.EXE")), 1);
        assert_eq!(c.choose(Some("other.exe")), 0);
        c.automatic = false;
        c.selected_profile = "game".into();
        assert_eq!(c.choose(None), 1);
        c.profiles[1].dpi = vec![0];
        assert!(c.validate().is_err());
    }
    #[test]
    fn separates_side_plates_and_native_from_host_actions() {
        let mut p = Profile::default();
        p.buttons.insert(
            0x40,
            Some(Binding::Action(ActionDto::Chord("Ctrl+C".into()))),
        );
        p.buttons.insert(
            0x41,
            Some(Binding::Special {
                special: "profile_next".into(),
            }),
        );
        p.buttons.insert(
            0x50,
            Some(Binding::Special {
                special: "dpi_cycle".into(),
            }),
        );
        let a = plan(&p, 3).unwrap();
        assert_eq!(a.specials[&KeyCode::F13], "profile_next");
        assert_eq!(a.records[&0x40], if cfg!(windows) { keyboard(0, 0x69) } else { keyboard(1, 6) });
        assert_eq!(a.assignments.len(), if cfg!(windows) { 2 } else { 1 });
        assert!(!a.records.contains_key(&0x50));
        let b = plan(&p, 4).unwrap();
        assert_eq!(b.records.len(), 1);
        assert_eq!(b.specials[&KeyCode::F13], "dpi_cycle");
    }
    #[test]
    fn rejects_missing_macros_unknown_buttons_and_excess_triggers() {
        let mut c = Controls::default();
        c.profiles[0].buttons.insert(
            0x40,
            Some(Binding::Action(ActionDto::Macro {
                name: "missing".into(),
            })),
        );
        assert!(c.validate().is_err());
        c.profiles[0].buttons.clear();
        for id in (0x40..=0x4b).chain([3]) {
            c.profiles[0].buttons.insert(
                id,
                Some(Binding::Special {
                    special: "dpi_up".into(),
                }),
            );
        }
        assert!(c.validate().is_err());
        c.profiles[0].buttons.clear();
        c.profiles[0].buttons.insert(1, None);
        assert!(c.validate().is_err());
    }
}
