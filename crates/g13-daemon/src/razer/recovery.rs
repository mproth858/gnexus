//! Write-ahead originals for the mouse's persistent live button table.
use super::{
    config::Record,
    protocol::{self as p, Report},
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io::Write, path::PathBuf};

type Io<'a> = dyn FnMut(Report) -> Result<Report, String> + 'a;
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    version: u8,
    devices: BTreeMap<String, BTreeMap<u8, Record>>,
}
impl Default for Document {
    fn default() -> Self {
        Self {
            version: 1,
            devices: BTreeMap::new(),
        }
    }
}

pub(super) struct Journal {
    path: Option<PathBuf>,
    pub identity: Result<String, String>,
    document: Option<Document>,
}
impl Journal {
    pub fn new(path: Option<PathBuf>, identity: Result<String, String>) -> Self {
        Self {
            path,
            identity,
            document: None,
        }
    }
    fn load(&mut self) -> Result<(), String> {
        self.identity.as_ref().map_err(Clone::clone)?;
        if self.document.is_some() {
            return Ok(());
        }
        let path = self
            .path
            .as_ref()
            .ok_or("No configuration directory for Naga button recovery")?;
        let document: Document = match std::fs::read(path) {
            Ok(data) => serde_json::from_slice(&data).map_err(|_| {
                "Invalid Naga button recovery file; originals were left untouched".to_string()
            })?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Document::default(),
            Err(e) => return Err(format!("Cannot read Naga button recovery file: {e}")),
        };
        if document.version != 1
            || document.devices.values().any(|buttons| {
                buttons
                    .iter()
                    .any(|(id, r)| !super::config::valid_button(*id) || r[1] > 5)
            })
        {
            return Err("Unsupported Naga button recovery file".into());
        }
        self.document = Some(document);
        Ok(())
    }
    fn commit(&mut self, document: Document) -> Result<(), String> {
        let path = self
            .path
            .as_ref()
            .ok_or("No configuration directory for Naga button recovery")?;
        let save = || -> std::io::Result<()> {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let temp = path.with_extension("json.tmp");
            let mut file = std::fs::File::create(&temp)?;
            file.write_all(&serde_json::to_vec_pretty(&document)?)?;
            file.sync_all()?;
            drop(file);
            std::fs::rename(temp, path)
        };
        save().map_err(|e| format!("Cannot save Naga button recovery file: {e}"))?;
        self.document = Some(document);
        Ok(())
    }
    pub fn transact(&mut self, io: &mut Io<'_>, request: Report) -> Result<Report, String> {
        self.apply(io, request, true)
    }
    fn apply(&mut self, io: &mut Io<'_>, request: Report, retire: bool) -> Result<Report, String> {
        if request[7..9] != [2, 0x0c] {
            return io(request);
        }
        if request[9] != 1 || request[11] != 0 || request[6] != 10 {
            return Err("Unsupported Naga button write".into());
        }
        self.load()?;
        let identity = self.identity.as_ref().map_err(Clone::clone)?.clone();
        let id = request[10];
        let desired: Record = request[12..19].try_into().unwrap();
        let current = p::read_button(id, &io(p::button(id))?)?;
        let mut document = self.document.as_ref().unwrap().clone();
        let entries = document.devices.entry(identity.clone()).or_default();
        // Even a failed write can have reached the mouse. Persist before sending.
        if current != desired && !entries.contains_key(&id) {
            entries.insert(id, current);
            self.commit(document)?;
        }
        let response = if current != desired {
            let response = io(request);
            if let Err(e) = &response
                && !p::usb_timeout(e)
            {
                return Err(e.clone());
            }
            // A send timeout is ambiguous. Read the exact slot once before
            // deciding whether this write committed. Never replay it here.
            let observed = io(p::button(id)).and_then(|r| p::read_button(id, &r));
            if observed? != desired {
                return Err(response
                    .err()
                    .unwrap_or_else(|| format!("Button {id:#x} did not confirm its assignment")));
            }
            response.unwrap_or(request)
        } else {
            request
        };
        let mut document = self.document.as_ref().unwrap().clone();
        if retire
            && let Some(entries) = document.devices.get_mut(&identity)
            && entries.get(&id) == Some(&desired)
        {
            entries.remove(&id);
            if entries.is_empty() {
                document.devices.remove(&identity);
            }
            self.commit(document)?;
        }
        Ok(response)
    }
    pub fn recover(&mut self, io: &mut Io<'_>) -> Result<bool, String> {
        self.load()?;
        let identity = self.identity.as_ref().map_err(Clone::clone)?.clone();
        let entries = self
            .document
            .as_ref()
            .unwrap()
            .devices
            .get(&identity)
            .cloned()
            .unwrap_or_default();
        if entries.is_empty() {
            return Ok(false);
        }
        p::ensure_normal_mode(io)?;
        let dpi = p::read_dpi(&io(p::dpi())?)?;
        let stages = p::restore_stages(&io(p::stages())?, dpi)?;
        let mut errors = Vec::new();
        for (id, record) in entries {
            if let Err(e) = self.apply(io, p::set_button(id, record), false) {
                if p::usb_timeout(&e) {
                    return Err(e);
                }
                errors.push(e);
            }
        }
        // A changed live binding may leave its previous key held until a mode
        // round trip. DPI/stages must follow the round trip, which resets them.
        for packet in [
            p::set_mode(true),
            p::set_mode(false),
            stages,
            p::set_dpi(dpi[0], dpi[1]),
        ] {
            if let Err(e) = io(packet) {
                errors.push(e);
            }
        }
        if errors.is_empty() {
            let mut document = self.document.as_ref().unwrap().clone();
            document.devices.remove(&identity);
            self.commit(document)?;
            log::info!("Naga pending original button assignments restored");
            Ok(true)
        } else {
            Err(format!(
                "Naga button recovery incomplete: {}",
                errors.join("; ")
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    static NEXT_FILE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    const OLD: Record = [2, 2, 0, 0x1e, 0, 0, 0];
    const SHIFT: Record = [2, 2, 0, 0x68, 0, 0, 0];
    struct File(PathBuf);
    impl File {
        fn new() -> Self {
            let name = format!(
                "gnexus-naga-recovery-{}-{}-{}",
                std::process::id(),
                NEXT_FILE.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            );
            let dir = std::env::temp_dir().join(name);
            std::fs::create_dir(&dir).unwrap();
            Self(dir.join("recovery.json"))
        }
        fn journal(&self, identity: &str) -> Journal {
            Journal::new(Some(self.0.clone()), Ok(identity.into()))
        }
        fn document(&self) -> Document {
            serde_json::from_slice(&std::fs::read(&self.0).unwrap()).unwrap()
        }
    }
    impl Drop for File {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
            let _ = std::fs::remove_file(self.0.with_extension("json.tmp"));
            let _ = std::fs::remove_dir(self.0.parent().unwrap());
        }
    }
    struct Mouse {
        binding: Record,
        writes: usize,
        dpi: [u16; 2],
        table: Report,
        mode: u8,
        fail_after_write: bool,
    }
    impl Default for Mouse {
        fn default() -> Self {
            Self {
                binding: OLD,
                writes: 0,
                dpi: [1600; 2],
                table: p::set_stages(&[400, 1600], 1).unwrap(),
                mode: 0,
                fail_after_write: false,
            }
        }
    }
    impl Mouse {
        fn call(&mut self, mut r: Report) -> Result<Report, String> {
            match (r[7], r[8]) {
                (2, 0x8c) => r[12..19].copy_from_slice(&self.binding),
                (2, 0x0c) => {
                    self.binding = r[12..19].try_into().unwrap();
                    self.writes += 1;
                    if self.fail_after_write {
                        return Err("Timeout after write".into());
                    }
                }
                (0, 0x84) => r[9] = self.mode,
                (0, 4) => {
                    self.mode = r[9];
                    self.dpi = [6400; 2];
                    self.table = p::set_stages(&[6400], 0).unwrap();
                }
                (4, 0x85) => {
                    r[10..12].copy_from_slice(&self.dpi[0].to_be_bytes());
                    r[12..14].copy_from_slice(&self.dpi[1].to_be_bytes());
                }
                (4, 0x86) => r[9..47].copy_from_slice(&self.table[9..47]),
                (4, 6) => self.table = r,
                (4, 5) => {
                    self.dpi = [
                        u16::from_be_bytes([r[10], r[11]]),
                        u16::from_be_bytes([r[12], r[13]]),
                    ]
                }
                _ => (),
            }
            Ok(r)
        }
    }
    #[test]
    fn stale_selection_and_driver_mode_recover_without_losing_original_sensitivity() {
        let file = File::new();
        let mut mouse = Mouse::default();
        file.journal("mouse-a")
            .transact(&mut |r| mouse.call(r), p::set_button(0x40, SHIFT))
            .unwrap();
        mouse.mode = 3;
        mouse.dpi = [3200; 2];
        mouse.table = p::set_stages(&[3600, 4600, 6400], 0).unwrap();
        mouse.table[10] = 4;
        let records = mouse.table[12..47].to_vec();
        file.journal("mouse-a")
            .recover(&mut |r| mouse.call(r))
            .unwrap();
        assert_eq!(mouse.mode, 0);
        assert_eq!(mouse.dpi, [3200; 2]);
        assert_eq!(&mouse.table[9..12], &[0, 1, 3]);
        assert_eq!(&mouse.table[12..47], records);
        assert_eq!(mouse.binding, OLD);
        assert!(file.document().devices.is_empty());
    }
    #[test]
    fn stale_driver_mode_recovers_originals_and_preserves_sensitivity() {
        let file = File::new();
        let mut mouse = Mouse::default();
        file.journal("mouse-a")
            .transact(&mut |r| mouse.call(r), p::set_button(0x40, SHIFT))
            .unwrap();
        mouse.mode = 3;
        let table = mouse.table;
        file.journal("mouse-a")
            .recover(&mut |r| {
                if r[7..9] == [2, 0x0c] {
                    assert_eq!(mouse.mode, 0);
                }
                mouse.call(r)
            })
            .unwrap();
        assert_eq!(mouse.mode, 0);
        assert_eq!(mouse.binding, OLD);
        assert_eq!(mouse.dpi, [1600; 2]);
        assert_eq!(mouse.table, table);
        assert!(file.document().devices.is_empty());
    }
    #[test]
    fn failed_mode_recovery_retains_originals_without_button_writes() {
        let file = File::new();
        let mut mouse = Mouse::default();
        file.journal("mouse-a")
            .transact(&mut |r| mouse.call(r), p::set_button(0x40, SHIFT))
            .unwrap();
        let writes = mouse.writes;
        mouse.mode = 3;
        let error = file
            .journal("mouse-a")
            .recover(&mut |r| {
                if r[7..9] == [0, 4] {
                    return Err("simulated mode failure".into());
                }
                mouse.call(r)
            })
            .unwrap_err();
        assert!(error.contains("simulated mode failure"));
        assert_eq!(mouse.writes, writes);
        assert_eq!(mouse.binding, SHIFT);
        assert_eq!(file.document().devices["mouse-a"][&0x40], OLD);
    }
    #[test]
    fn unconfirmed_mode_change_and_failed_sensitivity_restore_keep_the_journal() {
        for failure in [0, 1, 2] {
            let file = File::new();
            let mut mouse = Mouse::default();
            file.journal("mouse-a")
                .transact(&mut |r| mouse.call(r), p::set_button(0x40, SHIFT))
                .unwrap();
            mouse.mode = 3;
            let writes = mouse.writes;
            let mut mode_writes = 0;
            let error = file
                .journal("mouse-a")
                .recover(&mut |r| {
                    if r[7..9] == [0, 4] {
                        mode_writes += 1;
                        if failure == 0 {
                            return Ok(r);
                        } // Acknowledged, but firmware kept mode 3.
                    }
                    if (failure == 1 && r[7..9] == [4, 6]) || (failure == 2 && r[7..9] == [4, 5]) {
                        return Err("sensitivity restore failed".into());
                    }
                    mouse.call(r)
                })
                .unwrap_err();
            assert_eq!(mode_writes, 1, "Uncertain mode writes are never replayed");
            assert!(error.contains(if failure == 0 {
                "did not leave driver mode"
            } else {
                "sensitivity restore failed"
            }));
            assert_eq!(mouse.writes, writes);
            assert_eq!(file.document().devices["mouse-a"][&0x40], OLD);
        }
    }
    #[test]
    fn unknown_mode_and_unreadable_sensitivity_never_start_recovery_writes() {
        for unreadable in [false, true] {
            let file = File::new();
            let mut mouse = Mouse::default();
            file.journal("mouse-a")
                .transact(&mut |r| mouse.call(r), p::set_button(0x40, SHIFT))
                .unwrap();
            mouse.mode = if unreadable { 3 } else { 2 };
            assert!(
                file.journal("mouse-a")
                    .recover(&mut |r| {
                        assert_ne!(
                            r[8] & 0x80,
                            0,
                            "No writes before validating mode and sensitivity"
                        );
                        if unreadable && r[7..9] == [4, 0x86] {
                            return Err("stage read failed".into());
                        }
                        mouse.call(r)
                    })
                    .is_err()
            );
            assert_eq!(file.document().devices["mouse-a"][&0x40], OLD);
        }
    }
    #[test]
    fn originals_are_durable_before_write_and_removed_after_verified_restore() {
        let file = File::new();
        let mut journal = file.journal("mouse-a");
        let mut mouse = Mouse::default();
        journal
            .transact(
                &mut |r| {
                    if r[7..9] == [2, 0x0c] {
                        assert_eq!(file.document().devices["mouse-a"][&0x40], OLD);
                    }
                    mouse.call(r)
                },
                p::set_button(0x40, SHIFT),
            )
            .unwrap();
        journal
            .transact(&mut |r| mouse.call(r), p::set_button(0x40, SHIFT))
            .unwrap();
        assert_eq!(
            mouse.writes, 1,
            "Do not rewrite unchanged persistent bindings"
        );
        journal
            .transact(&mut |r| mouse.call(r), p::set_button(0x40, OLD))
            .unwrap();
        assert!(file.document().devices.is_empty());
    }
    #[test]
    fn crash_recovery_is_device_scoped_and_preserves_dpi() {
        let file = File::new();
        let mut mouse = Mouse::default();
        file.journal("mouse-a")
            .transact(&mut |r| mouse.call(r), p::set_button(0x40, SHIFT))
            .unwrap();
        assert!(
            !file
                .journal("mouse-b")
                .recover(&mut |_| panic!("Must not touch another mouse"))
                .unwrap()
        );
        assert!(file.document().devices.contains_key("mouse-a"));
        assert!(
            file.journal("mouse-a")
                .recover(&mut |r| mouse.call(r))
                .unwrap()
        );
        assert_eq!(mouse.binding, OLD);
        assert_eq!(mouse.dpi, [1600; 2]);
        assert!(file.document().devices.is_empty());
    }
    #[test]
    fn usb_timeout_reads_back_exact_slot_without_replaying_uncertain_write() {
        for committed in [false, true] {
            let file = File::new();
            let mut mouse = Mouse::default();
            let mut commands = Vec::new();
            let result = file.journal("mouse-a").transact(
                &mut |r| {
                    commands.push((r[8], r[10]));
                    if r[7..9] == [2, 0x0c] {
                        if committed {
                            mouse.call(r)?;
                        }
                        return Err("Naga USB timeout 02/0c send".into());
                    }
                    mouse.call(r)
                },
                p::set_button(0x40, SHIFT),
            );
            assert_eq!(result.is_ok(), committed);
            assert_eq!(commands, [(0x8c, 0x40), (0x0c, 0x40), (0x8c, 0x40)]);
            assert_eq!(file.document().devices["mouse-a"][&0x40], OLD);
            file.journal("mouse-a")
                .recover(&mut |r| mouse.call(r))
                .unwrap();
            assert_eq!(mouse.binding, OLD);
        }
    }
    #[test]
    fn failed_final_mode_reload_keeps_verified_original_until_recovery_finishes() {
        let file = File::new();
        let mut mouse = Mouse::default();
        let mut journal = file.journal("mouse-a");
        journal
            .transact(&mut |r| mouse.call(r), p::set_button(0x40, SHIFT))
            .unwrap();
        let error = journal
            .recover(&mut |r| {
                if r[7..9] == [0, 4] && r[9] == 3 {
                    return Err("Naga USB timeout 00/04 send".into());
                }
                mouse.call(r)
            })
            .unwrap_err();
        assert!(p::usb_timeout(&error));
        assert_eq!(mouse.binding, OLD);
        assert_eq!(file.document().devices["mouse-a"][&0x40], OLD);
        let writes = mouse.writes;
        file.journal("mouse-a")
            .recover(&mut |r| mouse.call(r))
            .unwrap();
        assert_eq!(mouse.writes, writes);
        assert!(file.document().devices.is_empty());
    }
    #[test]
    fn uncertain_writes_and_failed_verification_retain_originals() {
        let file = File::new();
        let mut mouse = Mouse {
            fail_after_write: true,
            ..Default::default()
        };
        assert!(
            file.journal("mouse-a")
                .transact(&mut |r| mouse.call(r), p::set_button(0x40, SHIFT))
                .is_err()
        );
        assert_eq!(file.document().devices["mouse-a"][&0x40], OLD);
        assert!(
            file.journal("mouse-a")
                .recover(&mut |mut r| {
                    if r[7..9] == [2, 0x8c] {
                        r[12..19].copy_from_slice(&SHIFT);
                        Ok(r)
                    } else if r[7..9] == [2, 0x0c] {
                        Ok(r)
                    } else {
                        mouse.call(r)
                    }
                })
                .is_err()
        );
        assert_eq!(file.document().devices["mouse-a"][&0x40], OLD);
        mouse.fail_after_write = false;
        file.journal("mouse-a")
            .recover(&mut |r| mouse.call(r))
            .unwrap();
        assert_eq!(mouse.binding, OLD);
    }
    #[test]
    fn corrupt_or_unwritable_recovery_file_prevents_button_writes() {
        let file = File::new();
        std::fs::write(&file.0, b"broken").unwrap();
        assert!(
            file.journal("mouse-a")
                .transact(
                    &mut |_| panic!("Corrupt journal must block HID"),
                    p::set_button(0x40, SHIFT)
                )
                .is_err()
        );
        let mut journal = Journal::new(Some(file.0.join("child.json")), Ok("mouse-a".into()));
        let mut mouse = Mouse::default();
        assert!(
            journal
                .transact(&mut |r| mouse.call(r), p::set_button(0x40, SHIFT))
                .is_err()
        );
        assert_eq!(mouse.writes, 0);
        let file = File::new();
        let mut journal = file.journal("mouse-a");
        journal
            .recover(&mut |_| panic!("Empty journal has no hardware recovery"))
            .unwrap();
        std::fs::write(file.0.with_extension("json.tmp"), b"block").unwrap();
        // A directory at the destination makes the final atomic rename fail.
        std::fs::create_dir(&file.0).unwrap();
        assert!(
            journal
                .transact(&mut |r| mouse.call(r), p::set_button(0x40, SHIFT))
                .is_err()
        );
        assert_eq!(mouse.writes, 0);
        std::fs::remove_dir(&file.0).unwrap();
    }
    #[test]
    fn ordinary_feature_calls_do_not_need_or_create_a_journal() {
        let file = File::new();
        let mut journal = file.journal("mouse-a");
        let mut mouse = Mouse::default();
        journal.transact(&mut |r| mouse.call(r), p::dpi()).unwrap();
        assert!(!file.0.exists());
    }
}
