//! Portable command catalog. Only resolved input actions are retained; Logitech
//! account, telemetry, lighting and audio settings never enter this model.
use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::format::{ActionDto, MacroDto, ModeDto, macro_from_dto};
use super::{FileDto, MatchRule, from_dto, lgs};
use crate::engine::bindings::MBank;
use crate::keycode::{HidUsage, KeyChord, KeyCode};

type CommandResult = Result<(ActionDto, Option<MacroDto>), String>;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Catalog {
    pub entries: Vec<Game>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Game {
    pub id: String,
    pub name: String,
    pub source: String,
    pub commands: Vec<Command>,
    /// G13 layouts only. Other devices' button numbers are never remapped to G13.
    pub profile: FileDto,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Command {
    pub id: String,
    pub name: String,
    pub category: String,
    pub action: Option<ActionDto>,
    pub sequence: Option<MacroDto>,
    pub unavailable: Option<String>,
    pub bindings: Vec<String>,
}

fn command(id: String, name: &str, category: &str, result: CommandResult) -> Command {
    let (action, sequence, unavailable) = match result {
        Ok((ActionDto::Chord(keys), seq)) => (
            Some(ActionDto::GameCommand {
                command: name.into(),
                keys,
            }),
            seq,
            None,
        ),
        Ok((a, seq)) => (Some(a), seq, None),
        Err(e) => (None, None, Some(e)),
    };
    Command {
        id,
        name: name.into(),
        category: category.into(),
        action,
        sequence,
        unavailable,
        bindings: Vec::new(),
    }
}

fn chord(names: impl IntoIterator<Item = impl AsRef<str>>) -> CommandResult {
    let keys = names
        .into_iter()
        .map(|n| {
            lgs::lgs_to_key(n.as_ref())
                .ok_or_else(|| format!("Unknown Logitech key: {}", n.as_ref()))
        })
        .collect::<Result<Vec<_>, _>>()?;
    if keys.is_empty() {
        return Err("No key mapping supplied".into());
    }
    Ok((ActionDto::Chord(KeyChord::new(keys).to_string()), None))
}

fn sequence(name: &str, steps: Vec<String>) -> CommandResult {
    if steps.is_empty() {
        return Err("Empty sequence".into());
    }
    let dto = MacroDto {
        mode: ModeDto::Once,
        steps,
    };
    macro_from_dto(name, &dto).map_err(|e| e.0)?;
    Ok((ActionDto::Macro { name: name.into() }, Some(dto)))
}

fn mouse_name(value: &str) -> Option<&'static str> {
    match value.to_ascii_lowercase().as_str() {
        "left" | "1" => Some("Left"),
        "right" | "2" => Some("Right"),
        "middle" | "3" => Some("Middle"),
        "back" | "4" => Some("Back"),
        "forward" | "5" => Some("Forward"),
        _ => None,
    }
}

/// Preserve multi-step commands as macros, including their delays. Never turn
/// a timed sequence into a chord or accept orphan releases/partially held keys.
fn lgs_command(body: Option<roxmltree::Node<'_, '_>>, name: &str) -> CommandResult {
    if let Ok(a) = lgs::convert_macro(body) {
        return Ok((a, None));
    }
    let b = body.ok_or("Empty command")?;
    if b.tag_name().name() != "multikey" {
        return lgs::convert_macro(body).map(|a| (a, None));
    }
    let mut steps = Vec::new();
    let mut held = HashSet::new();
    for e in b.children().filter(|n| n.is_element()) {
        match e.tag_name().name() {
            "key" | "mousebutton" => {
                let mouse = e.tag_name().name() == "mousebutton";
                let key = if mouse {
                    mouse_name(e.attribute("button").unwrap_or(""))
                        .ok_or("Unknown mouse button")?
                        .to_string()
                } else {
                    lgs::lgs_to_key(e.attribute("value").unwrap_or(""))
                        .ok_or("Unknown keyboard key")?
                        .name()
                        .to_string()
                };
                let token = format!("{mouse}:{key}");
                let op = match e.attribute("direction") {
                    Some("down") if held.insert(token.clone()) => "down",
                    Some("up") if held.remove(&token) => "up",
                    _ => return Err("Unbalanced or repeated input events".into()),
                };
                steps.push(format!("{}{op} {key}", if mouse { "mouse_" } else { "" }));
            }
            "delay" => {
                let ms = e
                    .attribute("milliseconds")
                    .and_then(|v| v.parse::<u32>().ok())
                    .ok_or("Unknown delay format")?;
                steps.push(format!("wait {ms}"));
            }
            other => return Err(format!("Unsupported LGS event: {other}")),
        }
    }
    if !held.is_empty() {
        return Err("Sequence leaves inputs held".into());
    }
    // A single mouse press/release is a held mouse button, just like a key.
    if steps.len() == 2
        && steps[0].starts_with("mouse_down ")
        && steps[1] == steps[0].replace("mouse_down", "mouse_up")
    {
        return Ok((
            ActionDto::Mouse {
                mouse: steps[0][11..].into(),
            },
            None,
        ));
    }
    sequence(name, steps)
}

pub fn lgs_catalog(xml: &str, source: &str) -> Result<Vec<Game>, String> {
    let doc = roxmltree::Document::parse(xml.trim_start_matches('\u{feff}'))
        .map_err(|e| e.to_string())?;
    let mut games = Vec::new();
    for (index, p) in doc
        .descendants()
        .filter(|n| n.tag_name().name() == "profile")
        .enumerate()
    {
        let name = p.attribute("name").unwrap_or("Unnamed profile");
        let mut commands = Vec::new();
        for m in p
            .children()
            .find(|n| n.tag_name().name() == "macros")
            .into_iter()
            .flat_map(|n| n.children())
            .filter(|n| n.tag_name().name() == "macro")
        {
            let label = m.attribute("name").unwrap_or("Unnamed command");
            commands.push(command(
                m.attribute("guid").unwrap_or(label).to_ascii_uppercase(),
                label,
                "Commands",
                lgs_command(m.children().find(|n| n.is_element()), label),
            ));
        }
        let mut profile = FileDto {
            name: name.into(),
            ..FileDto::default()
        };
        for n in p.children() {
            let path = match n.tag_name().name() {
                "target" => n.attribute("path"),
                "signature" => n.attribute("executable"),
                _ => None,
            };
            if let Some(path) = path {
                add_exe(&mut profile, path);
            }
        }
        let lookup: HashMap<_, _> = commands
            .iter()
            .enumerate()
            .map(|(i, c)| (c.id.clone(), i))
            .collect();
        let mut chosen = HashMap::new();
        for group in p.children().filter(|n| {
            n.tag_name().name() == "assignments"
                && n.attribute("devicecategory") == Some("Logitech.Gaming.LeftHandedController")
        }) {
            for a in group.children().filter(|n| {
                n.tag_name().name() == "assignment" && n.attribute("backup") != Some("true")
            }) {
                let ctx = a.attribute("contextid").unwrap_or("");
                let id = match ctx {
                    "G26" => "STICK_UP",
                    "G27" => "STICK_RIGHT",
                    "G28" => "STICK_DOWN",
                    "G29" => "STICK_LEFT",
                    other => other,
                };
                if !matches!(id, "STICK_UP" | "STICK_RIGHT" | "STICK_DOWN" | "STICK_LEFT")
                    && !g13_core::G13Key::from_id(id).is_some_and(|k| k.bit_index() < 25)
                {
                    continue;
                }
                let bank = match a.attribute("shiftstate") {
                    Some("1") => MBank::M1,
                    Some("2") => MBank::M2,
                    Some("3") => MBank::M3,
                    _ => continue,
                };
                let custom = a.attribute("original") != Some("true");
                let key = (bank, id.to_string());
                if chosen
                    .get(&key)
                    .is_none_or(|(was_custom, _)| custom || !was_custom)
                {
                    chosen.insert(
                        key,
                        (
                            custom,
                            a.attribute("macroguid").unwrap_or("").to_ascii_uppercase(),
                        ),
                    );
                }
            }
        }
        let mut notes = Vec::new();
        for ((bank, key), (_, guid)) in chosen {
            if let Some(&i) = lookup.get(&guid) {
                let c = &mut commands[i];
                c.bindings.push(format!("{bank:?} {key}"));
                if let Some(a) = &c.action {
                    profile.banks.get_mut(bank).keys.insert(key, a.clone());
                } else {
                    notes.push(format!(
                        "{bank:?} {key}: {} — {}",
                        c.name,
                        c.unavailable.as_deref().unwrap_or("Unsupported")
                    ));
                }
            } else {
                notes.push(format!("{bank:?} {key}: command missing from source"));
            }
        }
        // Keep each sequence under a unique name (duplicate labels may have different contents).
        attach_sequences(&mut profile, &mut commands);
        // Copy only G13 backlight data through the established importer.
        let fragment = format!(
            "<profiles>{}</profiles>",
            &xml.trim_start_matches('\u{feff}')[p.range()]
        );
        if let Ok(imported) = lgs::import(&fragment) {
            for bank in MBank::ALL {
                profile.banks.get_mut(bank).color = imported.dto.banks.get(bank).color.clone();
            }
        }
        from_dto(profile.clone()).map_err(|e| format!("{name}: {e}"))?;
        let id = format!(
            "{source}:{}",
            p.attribute("guid")
                .map(str::to_string)
                .unwrap_or_else(|| index.to_string())
        );
        // Some stock editions share a GUID (Skyrim / Special Edition).
        let id = if source == "LGS stock" {
            format!("{id}:{index}")
        } else {
            id
        };
        games.push(Game {
            id,
            name: name.into(),
            source: source.into(),
            commands,
            profile,
            notes,
        });
    }
    Ok(games)
}

fn add_exe(profile: &mut FileDto, path: &str) {
    let exe = path.rsplit(['\\', '/']).next().unwrap_or("");
    if exe.to_ascii_lowercase().ends_with(".exe")
        && !exe.eq_ignore_ascii_case("lcore.exe")
        && !profile
            .rules
            .iter()
            .any(|r| r.exe.as_ref().is_some_and(|e| e.eq_ignore_ascii_case(exe)))
    {
        profile.rules.push(MatchRule::exe(exe));
    }
}

fn attach_sequences(profile: &mut FileDto, commands: &mut [Command]) {
    for c in commands {
        if let Some(seq) = &c.sequence {
            let base = c.name.clone();
            let mut name = base.clone();
            let mut i = 2;
            while profile.macros.get(&name).is_some_and(|m| m != seq) {
                name = format!("{base} ({i})");
                i += 1;
            }
            profile.macros.insert(name.clone(), seq.clone());
            c.action = Some(ActionDto::Macro { name: name.clone() });
            for binding in &c.bindings {
                if let Some((bank, key)) = binding.split_once(' ') {
                    let b = match bank {
                        "M1" => MBank::M1,
                        "M2" => MBank::M2,
                        "M3" => MBank::M3,
                        _ => continue,
                    };
                    profile
                        .banks
                        .get_mut(b)
                        .keys
                        .insert(key.into(), ActionDto::Macro { name: name.clone() });
                }
            }
        }
    }
}

fn array<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}
fn string<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}
fn number(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str()?.parse().ok())
}

pub fn ghub_stock(json: &str) -> Result<Vec<Game>, String> {
    let root: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    if !root["applications"].is_array() {
        return Err("G HUB application catalog has no applications array".into());
    }
    let mut games = Vec::new();
    for (index, a) in array(&root, "applications").iter().enumerate() {
        let name = string(a, "name");
        let commands = array(a, "commands")
            .iter()
            .enumerate()
            .map(|(i, c)| {
                command(
                    i.to_string(),
                    string(c, "name"),
                    string(c, "category"),
                    chord(
                        array(c, "keystroke")
                            .iter()
                            .map(|k| k.as_str().unwrap_or("")),
                    ),
                )
            })
            .collect();
        let mut profile = FileDto {
            name: name.into(),
            ..FileDto::default()
        };
        for d in array(a, "detection") {
            add_exe(&mut profile, string(&d["winRegistry"], "executable"));
        }
        games.push(Game {
            id: format!("ghub-stock:{}:{index}", string(a, "applicationId")),
            name: name.into(),
            source: "G HUB stock".into(),
            commands,
            profile,
            notes: Vec::new(),
        });
    }
    Ok(games)
}

fn hid_key(code: u64) -> Option<KeyCode> {
    if (224..=231).contains(&code) {
        KeyCode::from_hid(HidUsage::Modifier(1 << (code - 224)))
    } else {
        KeyCode::from_hid(HidUsage::Key(u8::try_from(code).ok()?))
    }
}

fn ghub_macro(m: &Value, name: &str) -> CommandResult {
    match string(m, "type") {
        "KEYSTROKE" => {
            let k = &m["keystroke"];
            let mut keys = Vec::new();
            if !k["modifiers"].is_null() && !k["modifiers"].is_array() {
                return Err("Unknown modifier format".into());
            }
            for modifier in array(k, "modifiers") {
                let code = number(modifier)
                    .filter(|n| (224..=231).contains(n))
                    .ok_or("Unknown HID modifier")?;
                keys.push(hid_key(code).unwrap());
            }
            if !k["code"].is_null() {
                let code = number(&k["code"]).ok_or("Invalid HID key code")?;
                if code != 0 {
                    keys.push(hid_key(code).ok_or("Unknown HID key")?);
                }
            }
            if keys.is_empty() {
                return Err("No keyboard mapping".into());
            }
            Ok((ActionDto::Chord(KeyChord::new(keys).to_string()), None))
        }
        "SEQUENCE" => {
            let s = &m["sequence"];
            if s["useSimpleActions"] != true
                || s["useToggleActions"] == true
                || s["useRepeatActions"] == true
                || s["useHeldActions"] == true
                || [
                    "heldSequence",
                    "pressSequence",
                    "releaseSequence",
                    "toggleSequence",
                ]
                .iter()
                .any(|k| !array(&s[k], "components").is_empty())
            {
                return Err(
                    "G HUB toggle/held/press-release sequences require manual recreation".into(),
                );
            }
            let mut steps = Vec::new();
            let mut held = HashSet::new();
            for event in array(&s["simpleSequence"], "components") {
                if event.as_object().is_none_or(|o| o.len() != 1) {
                    return Err("Unknown sequence component".into());
                }
                if let Some(k) = event.get("keyboard") {
                    let key = number(&k["hidUsage"])
                        .and_then(hid_key)
                        .ok_or("Unknown sequence HID key")?;
                    let down = if k["isDown"].is_null() {
                        false
                    } else {
                        k["isDown"].as_bool().ok_or("Invalid key direction")?
                    };
                    if !(if down {
                        held.insert(key)
                    } else {
                        held.remove(&key)
                    }) {
                        return Err("Unbalanced sequence".into());
                    }
                    steps.push(format!("{} {key}", if down { "down" } else { "up" }));
                } else if let Some(d) = event.get("delay") {
                    let ms = number(&d["durationMs"]).ok_or("Unknown delay")?;
                    steps.push(format!("wait {ms}"));
                } else {
                    return Err("Unsupported sequence event".into());
                }
            }
            if !held.is_empty() {
                return Err("Sequence leaves keys held".into());
            }
            sequence(name, steps)
        }
        other => Err(format!(
            "G HUB {other} action is not a portable input command"
        )),
    }
}

/// Standard G HUB keyboard/mouse cards are generated identifiers, absent from
/// the personal cards array. Only their documented-in-data input forms are decoded.
fn builtin_card(id: &str) -> Option<(String, CommandResult)> {
    let tail = id.strip_prefix("0f82f693-5b78-4cf5-867e-")?;
    if tail.len() != 12 || !tail.is_ascii() || !tail.ends_with("00000000") {
        return None;
    }
    let code = u64::from_str_radix(&tail[2..4], 16).ok()?;
    match &tail[..2] {
        "01" => {
            let k = hid_key(code)?;
            Some((
                k.name().into(),
                Ok((ActionDto::Chord(k.name().into()), None)),
            ))
        }
        "02" => {
            let name = mouse_name(&code.to_string())?;
            Some((
                format!("Mouse {name}"),
                Ok((ActionDto::Mouse { mouse: name.into() }, None)),
            ))
        }
        _ => None,
    }
}

pub fn ghub_personal(json: &str) -> Result<Vec<Game>, String> {
    let root: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    if !root["profiles"]["profiles"].is_array() {
        return Err("G HUB settings have no profiles array".into());
    }
    let apps: HashMap<_, _> = array(&root["applications"], "applications")
        .iter()
        .map(|a| (string(a, "applicationId"), a))
        .collect();
    let cards: HashMap<_, _> = array(&root["cards"], "cards")
        .iter()
        .map(|c| (string(c, "id"), c))
        .collect();
    let mut games = Vec::new();
    for p in array(&root["profiles"], "profiles") {
        let app = apps
            .get(string(p, "applicationId"))
            .copied()
            .unwrap_or(&Value::Null);
        let game = match string(app, "name") {
            "APPLICATION_NAME_DESKTOP" => "Desktop",
            "" => "Unknown game",
            n => n,
        };
        let label = match string(p, "name") {
            "PROFILE_NAME_DEFAULT" => "Default",
            n => n,
        };
        let name = format!("{game} · {label}");
        let mut commands = Vec::new();
        let mut indices: HashMap<String, usize> = HashMap::new();
        // All game commands, plus custom commands associated with the game or profile.
        for c in array(&root["cards"], "cards").iter().filter(|c| {
            c.get("macro").is_some()
                && (string(c, "applicationId") == string(p, "applicationId")
                    || string(c, "profileId") == string(p, "id"))
        }) {
            let id = string(c, "id");
            let category = if c["readOnly"] == true {
                "Game commands"
            } else {
                "My commands"
            };
            indices.insert(id.into(), commands.len());
            commands.push(command(
                id.into(),
                string(c, "name"),
                category,
                ghub_macro(&c["macro"], string(c, "name")),
            ));
        }
        for a in array(p, "assignments") {
            let slot = string(a, "slotId");
            // Ignore device configuration cards, keep only button/scroll assignments.
            if !slot.contains("_m1") && !slot.contains("_m2") && !slot.contains("_m3") {
                continue;
            }
            let id = string(a, "cardId");
            let i = if let Some(&i) = indices.get(id) {
                i
            } else {
                let c = if let Some(c) = cards.get(id).filter(|c| c.get("macro").is_some()) {
                    command(
                        id.into(),
                        string(c, "name"),
                        "Assigned commands",
                        ghub_macro(&c["macro"], string(c, "name")),
                    )
                } else if let Some((name, result)) = builtin_card(id) {
                    command(id.into(), &name, "Assigned keys", result)
                } else {
                    // Keep unsupported device functions visible; do not invent key mappings.
                    command(
                        id.into(),
                        &format!("Device function ({slot})"),
                        "Device functions",
                        Err("Device-specific function or unresolved G HUB card".into()),
                    )
                };
                let i = commands.len();
                commands.push(c);
                indices.insert(id.into(), i);
                i
            };
            commands[i].bindings.push(slot.into());
        }
        let mut profile = FileDto {
            name: name.clone(),
            ..FileDto::default()
        };
        add_exe(&mut profile, string(app, "applicationPath"));
        for d in array(app, "detection") {
            add_exe(&mut profile, string(&d["winRegistry"], "executable"));
        }
        attach_sequences(&mut profile, &mut commands);
        let notes=vec!["Original G HUB device/button locations are shown beside commands. A new G13 profile starts with unassigned controls; choose where each command goes.".into()];
        games.push(Game {
            id: format!("ghub-personal:{}", string(p, "id")),
            name,
            source: "G HUB personal".into(),
            commands,
            profile,
            notes,
        });
    }
    Ok(games)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn lgs_games_preserve_names_layouts_sequences_and_custom_precedence() {
        let xml = r#"<profiles xmlns="http://www.logitech.com/Cassandra/2010.7/Profile">
        <profile name="Example" guid="game"><signature executable="game.exe"/>
        <macros><macro guid="one" name="Hot Bar Slot 1"><multikey><key value="1" direction="down"/><key value="1" direction="up"/></multikey></macro>
        <macro guid="two" name="Chat"><multikey><key value="H" direction="down"/><key value="H" direction="up"/><delay milliseconds="60"/><key value="I" direction="down"/><key value="I" direction="up"/></multikey></macro>
        <macro guid="three" name="Custom"><keystroke><key value="F8"/></keystroke></macro>
        <macro guid="bad" name="Script"><script/></macro></macros>
        <assignments devicecategory="Logitech.Gaming.LeftHandedController">
        <assignment contextid="G1" macroguid="one" shiftstate="1" original="true"/>
        <assignment contextid="G1" macroguid="three" shiftstate="1" original="false"/>
        <assignment contextid="G1" macroguid="one" shiftstate="1" original="true"/>
        <assignment contextid="G2" macroguid="two" shiftstate="2"/>
        <assignment contextid="G2" macroguid="one" shiftstate="2" backup="true"/>
        </assignments></profile><profile name="Second" guid="other"><macros/></profile></profiles>"#;
        let games = lgs_catalog(xml, "LGS stock").unwrap();
        assert_eq!(games.len(), 2);
        let g = &games[0];
        assert_eq!(
            g.commands[0].action,
            Some(ActionDto::GameCommand {
                command: "Hot Bar Slot 1".into(),
                keys: "1".into()
            })
        );
        assert_eq!(
            g.profile.banks.m1.keys["G1"],
            ActionDto::GameCommand {
                command: "Custom".into(),
                keys: "F8".into()
            }
        );
        assert_eq!(
            g.profile.macros["Chat"].steps,
            vec!["down H", "up H", "wait 60", "down I", "up I"]
        );
        assert!(g.commands[3].action.is_none());
        let text = super::super::dto_to_toml(&g.profile).unwrap();
        let loaded: FileDto = toml::from_str(&text).unwrap();
        assert_eq!(loaded, g.profile);
        from_dto(loaded).unwrap();
    }

    #[test]
    fn ghub_stock_and_personal_commands_keep_modifiers_delays_and_sources() {
        let stock=ghub_stock(r#"{"applications":[{"applicationId":"g","name":"Example","commands":[{"name":"Pet Attack","category":"Pet","keystroke":["RCTRL","1"]}]}]}"#).unwrap();
        assert_eq!(
            stock[0].commands[0].action,
            Some(ActionDto::GameCommand {
                command: "Pet Attack".into(),
                keys: "RightCtrl+1".into()
            })
        );
        let sequence = json!({"type":"SEQUENCE","sequence":{"useSimpleActions":true,"simpleSequence":{"components":[
            {"keyboard":{"hidUsage":"224","isDown":true}},{"delay":{"durationMs":50}},
            {"keyboard":{"hidUsage":"30","isDown":true}},{"delay":{"durationMs":25}},
            {"keyboard":{"hidUsage":"30"}},{"keyboard":{"hidUsage":"224"}}]}}});
        let data = json!({"applications":{"applications":[{"applicationId":"g","name":"Example"}]},
            "profiles":{"profiles":[{"id":"p","applicationId":"g","name":"Mine","assignments":[{"cardId":"custom","slotId":"g915_g1_m2"}]}]},
            "cards":{"cards":[{"id":"custom","applicationId":"g","name":"C1","macro":sequence},
            {"id":"key","applicationId":"g","name":"Pet Attack","macro":{"type":"KEYSTROKE","keystroke":{"code":30,"modifiers":[228]}}}]}});
        let personal = ghub_personal(&data.to_string()).unwrap();
        let p = &personal[0];
        assert_eq!(p.name, "Example · Mine");
        assert_eq!(p.source, "G HUB personal");
        assert_eq!(p.commands[0].bindings, vec!["g915_g1_m2"]);
        assert!(
            p.profile.banks.m2.keys.is_empty(),
            "G915 slots are not implicitly G13 slots"
        );
        assert_eq!(
            p.profile.macros["C1"].steps,
            vec![
                "down LeftCtrl",
                "wait 50",
                "down 1",
                "wait 25",
                "up 1",
                "up LeftCtrl"
            ]
        );
        assert_eq!(p.commands[1].action, stock[0].commands[0].action);
        from_dto(p.profile.clone()).unwrap();
    }

    #[test]
    fn unsupported_ghub_events_are_not_partially_imported() {
        for m in [
            json!({"type":"KEYSTROKE","keystroke":{"code":"unknown","modifiers":[224]}}),
            json!({"type":"KEYSTROKE","keystroke":{"code":30,"modifiers":[500]}}),
            json!({"type":"SEQUENCE","sequence":{"useToggleActions":true}}),
            json!({"type":"SEQUENCE","sequence":{"useRepeatActions":true,"useSimpleActions":true}}),
            json!({"type":"SEQUENCE","sequence":{"useSimpleActions":true,"simpleSequence":{"components":[{"keyboard":{"hidUsage":30,"isDown":true}}]}}}),
            json!({"type":"SEQUENCE","sequence":{"useSimpleActions":true,"simpleSequence":{"components":[{"keyboard":{"hidUsage":30}},{"text":"hello"}]}}}),
        ] {
            assert!(ghub_macro(&m, "unsafe").is_err());
        }
    }
}
