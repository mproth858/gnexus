//! App preferences (`studio.json` next to the `profiles` directory).
//! "Start with Windows" itself is not stored here: the autostart plugin
//! owns that state (registry `Run` key on Windows, XDG autostart on Linux).

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// When launched at login, stay in the notification area (no window).
    pub start_minimized: bool,
    /// Closing the window hides it to the notification area; the G13 keeps working.
    pub close_to_tray: bool,
    /// G-key (`"G25"`…) that opens the in-game overlay; `None` = no overlay.
    pub overlay_key: Option<String>,
    /// Where the overlay panel sits: `"left"`, `"center"` or `"right"`.
    pub overlay_position: String,
    /// Interface language (`"fr"`, `"en"`, `"de"`, `"it"`, `"es"`); `None` = the system's.
    pub language: Option<String>,
    /// Keyboard drawn in the key picker (`"azerty"`, `"us"`, `"qwertz"`, `"it"`, `"es"`); `None` = the language's.
    pub keyboard_layout: Option<String>,
    /// Scheduled backup of the whole configuration: `"off"`, `"daily"`, `"weekly"` or `"monthly"`.
    pub auto_backup: String,
    /// Scheduled backups kept (the oldest are deleted).
    pub auto_backup_keep: u32,
    /// Shared color swatches for every device and both app windows.
    pub custom_colors: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            start_minimized: true,
            close_to_tray: true,
            overlay_key: Some("G25".into()),
            overlay_position: "right".into(),
            language: Some("en".into()),
            keyboard_layout: None,
            auto_backup: "weekly".into(),
            auto_backup_keep: 10,
            custom_colors: Vec::new(),
        }
    }
}

impl Settings {
    pub fn edit_color(&mut self, color: &str, remove: bool) -> Result<(), String> {
        let color = color.trim();
        if color.len() != 7 || !color.starts_with('#') || !color[1..].bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err("Use a six-digit hex color, such as #19E3CF".into());
        }
        let color = color.to_ascii_uppercase();
        if remove {
            self.custom_colors.retain(|c| !c.eq_ignore_ascii_case(&color));
        } else if !self.custom_colors.iter().any(|c| c.eq_ignore_ascii_case(&color)) {
            if self.custom_colors.len() >= 48 {
                return Err("Your palette is full. Remove a saved color to add another.".into());
            }
            self.custom_colors.push(color);
        }
        Ok(())
    }

    /// Only new/changed assignments claim an overlay key; unrelated profile edits
    /// must not undo an overlay shortcut the user explicitly enabled later.
    pub fn clear_assigned_overlay(
        &mut self,
        previous: &g13_daemon::profiles::FileDto,
        next: &g13_daemon::profiles::FileDto,
        assigned_keys: &[String],
    ) -> Option<String> {
        use g13_daemon::engine::bindings::MBank;
        let key = self.overlay_key.as_ref()?;
        let assigned = [MBank::M1, MBank::M2, MBank::M3].into_iter().any(|bank| {
            let action = next.banks.get(bank).keys.get(key);
            action.is_some()
                && (assigned_keys.contains(key) || action != previous.banks.get(bank).keys.get(key))
        });
        if assigned { self.overlay_key.take() } else { None }
    }

    pub fn path(profiles_dir: Option<&Path>) -> Option<PathBuf> {
        profiles_dir.and_then(Path::parent).map(|d| d.join("studio.json"))
    }

    pub fn load(path: Option<&Path>) -> Self {
        path.and_then(|p| fs::read_to_string(p).ok())
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    #[cfg(test)]
    fn parse(text: &str) -> Self {
        serde_json::from_str(text).unwrap()
    }

    pub fn save(&self, path: Option<&Path>) -> Result<(), String> {
        let Some(path) = path else { return Ok(()) };
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        fs::write(path, text).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_palette_is_validated_deduplicated_and_persisted() {
        let mut settings = Settings::parse(r#"{"overlay_key":null}"#);
        assert!(settings.custom_colors.is_empty());
        settings.edit_color("#12abEF", false).unwrap();
        settings.edit_color("#12ABef", false).unwrap();
        assert_eq!(settings.custom_colors, vec!["#12ABEF"]);
        assert!(settings.edit_color("not a color", false).is_err());
        assert_eq!(settings.custom_colors.len(), 1);
        let dir = std::env::temp_dir().join(format!("gnexus-palette-test-{}", std::process::id()));
        let path = dir.join("studio.json");
        settings.save(Some(&path)).unwrap();
        let mut restored = Settings::load(Some(&path));
        assert_eq!(restored, settings);
        restored.edit_color("#12abef", true).unwrap();
        restored.save(Some(&path)).unwrap();
        assert!(Settings::load(Some(&path)).custom_colors.is_empty());
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn assignments_claim_overlay_key_in_any_bank_but_other_edits_do_not() {
        use g13_daemon::profiles::{FileDto, format::ActionDto};
        let old = FileDto::default();
        let mut next = old.clone();
        next.banks.m3.keys.insert("G25".into(), ActionDto::GameCommand {
            command: "Autorun".into(), keys: "NumLock".into(),
        });
        let mut settings = Settings::default();
        assert_eq!(settings.clear_assigned_overlay(&old, &next, &[]).as_deref(), Some("G25"));
        assert_eq!(settings.overlay_key, None);

        settings.overlay_key = Some("G25".into());
        let mut renamed = next.clone();
        renamed.name = "Renamed".into();
        assert_eq!(settings.clear_assigned_overlay(&next, &renamed, &[]), None);
        assert_eq!(settings.clear_assigned_overlay(&next, &renamed, &["G1".into()]), None);
        assert_eq!(settings.clear_assigned_overlay(&next, &renamed, &["G25".into()]).as_deref(), Some("G25"));

        settings.overlay_key = Some("G25".into());
        assert_eq!(settings.clear_assigned_overlay(&next, &old, &[]), None, "deleting a binding doesn't disable the overlay");
        let mut changed = next.clone();
        changed.banks.m3.keys.insert("G25".into(), ActionDto::Chord("Alt+7".into()));
        assert_eq!(settings.clear_assigned_overlay(&next, &changed, &[]).as_deref(), Some("G25"));
    }

    #[test]
    fn older_files_get_the_default_overlay_key() {
        let s = Settings::parse(r#"{ "start_minimized": true, "close_to_tray": true }"#);
        assert_eq!(s.overlay_key.as_deref(), Some("G25"));
        assert_eq!(s.language.as_deref(), Some("en"));
        assert_eq!(Settings::parse(r#"{ "language": "de" }"#).language.as_deref(), Some("de"));
        assert_eq!(Settings::parse(r#"{ "language": null }"#).language, None);
        let s = Settings::parse(r#"{ "overlay_key": null }"#);
        assert_eq!(s.overlay_key, None, "explicitly disabled stays disabled");
    }
}
