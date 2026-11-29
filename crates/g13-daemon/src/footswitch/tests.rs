use super::*;
use crate::profiles::format::ActionDto;
use protocol::Transport;
use std::{cell::RefCell, collections::VecDeque};

const B: [u8; 8] = [8, 1, 0, 5, 0, 0, 0, 0];
const C: [u8; 8] = [8, 1, 0, 6, 0, 0, 0, 0];
fn key(name: &str) -> Assignment {
    Assignment::Action(ActionDto::Chord(name.into()))
}

// Model the pedal's slot header, padded data chunks and replies, including write ACKs.
struct Mock {
    slot: RefCell<Vec<u8>>,
    replies: RefCell<VecDeque<[u8; 8]>>,
    staging: RefCell<Option<(usize, Vec<u8>)>>,
    headers: RefCell<usize>,
}
impl Mock {
    fn new() -> Self {
        Self {
            slot: RefCell::new(B.to_vec()),
            replies: RefCell::default(),
            staging: RefCell::default(),
            headers: RefCell::default(),
        }
    }
}
impl Transport for Mock {
    fn send(&self, p: [u8; 8]) -> Result<(), String> {
        let mut staging = self.staging.borrow_mut();
        if let Some((len, data)) = staging.as_mut() {
            data.extend_from_slice(&p[..8.min(*len - data.len())]);
            if data.len() == *len {
                self.slot.replace(data.clone());
                self.replies
                    .borrow_mut()
                    .push_back([0x81, 0x55, 0, 0, 0, 0, 0, 0]);
                *staging = None;
            }
        } else if p == [1, 0x82, 8, 2, 0, 0, 0, 0] {
            for chunk in self.slot.borrow().chunks(8) {
                let mut block = [0; 8];
                block[..chunk.len()].copy_from_slice(chunk);
                self.replies.borrow_mut().push_back(block);
            }
        } else if p == [1, 0x81, p[2], 2, 0, 0, 0, 0] {
            *self.headers.borrow_mut() += 1;
            *staging = Some((p[2] as usize, Vec::new()));
        } else {
            return Err(format!("unexpected FS22 command {p:?}"));
        }
        Ok(())
    }
    fn receive(&self, _timeout: Duration) -> Result<[u8; 8], String> {
        self.replies
            .borrow_mut()
            .pop_front()
            .ok_or("no response".into())
    }
}
fn scratch() -> PathBuf {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let index = NEXT.fetch_add(1, Ordering::Relaxed);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("gnexus-fs22-{}-{stamp}-{index}", std::process::id()))
}
#[test]
fn encodes_supported_assignments_and_rejects_unsupported_actions() {
    assert_eq!(
        key("LeftCtrl+C").record().unwrap(),
        [8, 1, 1, 6, 0, 0, 0, 0]
    );
    assert_eq!(
        key("RightShift").record().unwrap(),
        [8, 1, 0x20, 0, 0, 0, 0, 0]
    );
    let named: Assignment =
        serde_json::from_str(r#"{"command":"Back","keys":"LeftAlt+Left"}"#).unwrap();
    assert_eq!(named.record().unwrap(), [8, 1, 4, 0x50, 0, 0, 0, 0]);
    for (js, byte, expected) in [(r#"{"mouse":"Right"}"#, 4, 2), (r#"{"wheel":-1}"#, 7, 255)] {
        let a: Assignment = serde_json::from_str(js).unwrap();
        assert_eq!(a.record().unwrap()[byte], expected);
    }
    for js in [
        r#"{"macro":"A"}"#,
        r#"{"mouse":"Back"}"#,
        r#"{"wheel":1,"horizontal":true}"#,
        r#""A+B""#,
        r#"{"sequence":["LeftCtrl"]}"#,
        r#""VolumeUp""#,
    ] {
        let a: Assignment = serde_json::from_str(js).unwrap();
        assert!(a.record().is_err(), "{js}");
    }
    assert!(equivalent(&[4, 1, 0, 5], &B));
    assert!(!equivalent(&C, &B));
    assert!(!protocol::restorable(&[8, 1, 0]));
}
#[test]
fn sequences_use_only_center_and_verify_all_chunks() {
    let io = Mock::new();
    let record = Assignment::Sequence {
        sequence: vec!["A".into(); 38],
    }
    .record()
    .unwrap();
    assert_eq!(record.len(), 40);
    assert_eq!(record[..3], [40, 4, 4]);
    assert_eq!(write_verified(&io, &record).unwrap(), record);
    assert!(
        Assignment::Sequence {
            sequence: vec!["A".into(); 39]
        }
        .record()
        .is_err()
    );
    io.replies.borrow_mut().push_back(B);
    assert!(write_verified(&io, &C).is_err());
    io.replies.borrow_mut().clear();
    io.slot.replace(vec![0; 8]);
    assert!(read(&io).is_err());
}
#[test]
fn original_survives_restart_external_edit_and_profile_fallback() {
    let dir = scratch();
    let io = Mock::new();
    let mut j = Journal::open(Some(&dir)).unwrap();
    assert_eq!(j.apply(&io, "pedal", None, false).unwrap(), B);
    assert_eq!(*io.headers.borrow(), 0);
    assert_eq!(j.apply(&io, "pedal", Some(&key("C")), true).unwrap(), C);
    assert_eq!(j.apply(&io, "pedal", Some(&key("C")), false).unwrap(), C);
    assert_eq!(*io.headers.borrow(), 1);
    let mut j = Journal::open(Some(&dir)).unwrap();
    assert_eq!(j.apply(&io, "pedal", None, false).unwrap(), B);
    assert!(j.entries.is_empty());
    j.apply(&io, "pedal", Some(&key("C")), true).unwrap();
    let external = key("D").record().unwrap();
    io.slot.replace(external.clone());
    assert!(j.apply(&io, "pedal", None, false).is_err());
    assert_eq!(*io.slot.borrow(), external);
    j.apply(&io, "pedal", Some(&key("C")), true).unwrap();
    assert_eq!(j.apply(&io, "pedal", None, false).unwrap(), external);
    io.slot.replace(vec![8, 0xee, 0, 0, 0, 0, 0, 0]);
    assert!(j.apply(&io, "pedal", Some(&key("C")), true).is_err());
    fs::remove_file(dir.join("fs22-recovery.json")).unwrap();
    fs::remove_dir(dir).unwrap();
}

#[test]
fn assignments_follow_game_selection_and_survive_restart() {
    let dir = scratch();
    let shared = Shared::open(Some(&dir)).unwrap();
    let mut catalog = shared.snapshot();
    let mut game = catalog.controls.profiles[0].clone();
    game.id = "pedal-game".into();
    game.name = "Pedal game".into();
    game.apps = vec!["pedal-game.exe".into()];
    catalog.controls.profiles.push(game);
    catalog.controls.automatic = true;
    shared
        .save_controls(&catalog.controls, &Default::default(), catalog.revision)
        .unwrap();
    let fallback = shared.target().id.clone();
    // The prior version's JSON has no pedal field.
    assert!(
        !fs::read_to_string(dir.join("app-profiles.json"))
            .unwrap()
            .contains("\"pedal\":")
    );
    let shared = Shared::open(Some(&dir)).unwrap();
    shared.focus(Some("pedal-game.exe"));
    assert_eq!(shared.target().id, "pedal-game");
    shared
        .save_device("pedal-game", |slot| slot.pedal = Some(key("C")))
        .unwrap();
    shared.focus(None);
    assert_eq!(shared.target().id, fallback);
    assert_eq!(shared.devices(&fallback).pedal, None);
    assert!(
        shared
            .save_device("pedal-game", |s| s.pedal = None)
            .is_err()
    );
    assert_eq!(
        Shared::open(Some(&dir))
            .unwrap()
            .devices("pedal-game")
            .pedal,
        Some(key("C"))
    );
    fs::remove_file(dir.join("app-profiles.json")).unwrap();
    fs::remove_dir(dir).unwrap();
}

#[test]
#[ignore = "Opt-in HAL hardware test. Temporarily writes C to an FS22 currently mapped to B."]
fn hardware_save_and_restore() {
    assert_eq!(std::env::var("GNEXUS_FS22_TEST").as_deref(), Ok("B-C-B"));
    let dir = scratch();
    let api = HidApi::new().unwrap();
    let session = open(&api, detect(&api).unwrap().expect("FS22 is not connected")).unwrap();
    assert_eq!(read(&session.dev).unwrap(), B);
    drop(session);
    let shared = Shared::open(Some(&dir)).unwrap();
    let scope = shared.target().id.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let (cmd, rx) = std::sync::mpsc::channel();
    let (out, statuses) = std::sync::mpsc::channel();
    let handle = spawn(
        rx,
        move |s| {
            let _ = out.send(s);
        },
        shared.clone(),
        Some(dir.clone()),
        stop.clone(),
    )
    .unwrap();
    let result = (|| -> Result<(), String> {
        let initial = statuses
            .recv_timeout(Duration::from_secs(8))
            .map_err(|e| e.to_string())?;
        if !initial.connected || initial.onboard.as_deref() != Some("B") {
            return Err(format!("Unexpected initial state {initial:?}"));
        }
        let (reply, response) = std::sync::mpsc::channel();
        cmd.send(Save {
            profile: scope.clone(),
            assignment: Some(key("C")),
            reply,
        })
        .map_err(|e| e.to_string())?;
        let applied = response
            .recv_timeout(Duration::from_secs(8))
            .map_err(|e| e.to_string())??;
        if applied.onboard.as_deref() != Some("C") || shared.devices(&scope).pedal != Some(key("C"))
        {
            return Err(format!("Unexpected save result {applied:?}"));
        }
        Ok(())
    })();
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
    let session = open(&api, detect(&api).unwrap().unwrap()).unwrap();
    let final_slot = read(&session.dev).unwrap();
    assert_eq!(
        final_slot,
        B,
        "expected original on normal worker shutdown, recovery at {}",
        dir.display()
    );
    result.unwrap();
    for file in ["fs22-recovery.json", "app-profiles.json"] {
        fs::remove_file(dir.join(file)).unwrap();
    }
    fs::remove_dir(dir).unwrap();
    println!("FS22 read B, saved and read C, then restored and read B after shutdown");
}
