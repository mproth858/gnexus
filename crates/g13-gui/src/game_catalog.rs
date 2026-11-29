//! Read installed Logitech catalogs and a read-only G HUB SQLite snapshot.
//! Cache only portable game/command data in G Nexus's configuration directory.
use g13_daemon::profiles::game_catalog::{self as parse, Catalog, Game};
use serde::Serialize;
use std::path::{Path, PathBuf};

pub const CACHE_FILE: &str = "game-commands.json";

#[derive(Serialize)]
pub struct Summary {
    pub entries: Vec<Entry>,
    pub warnings: Vec<String>,
}
#[derive(Serialize)]
pub struct Entry {
    id: String,
    name: String,
    source: String,
    commands: usize,
    available: usize,
    layout: bool,
}
pub fn summary(c: &Catalog) -> Summary {
    Summary {
        entries: c
            .entries
            .iter()
            .map(|g| Entry {
                id: g.id.clone(),
                name: g.name.clone(),
                source: g.source.clone(),
                commands: g.commands.len(),
                available: g.commands.iter().filter(|c| c.action.is_some()).count(),
                layout: [
                    &g.profile.banks.m1,
                    &g.profile.banks.m2,
                    &g.profile.banks.m3,
                ]
                .iter()
                .any(|b| !b.keys.is_empty()),
            })
            .collect(),
        warnings: c.warnings.clone(),
    }
}

pub fn read_ghub(path: &Path) -> Result<Vec<Game>, String> {
    // A SQLite read sees the current WAL as well as the main database. Never
    // copy just settings.db, which can omit recently saved personal macros.
    let db =
        rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|e| format!("G HUB settings: {e}"))?;
    db.busy_timeout(std::time::Duration::from_secs(2))
        .map_err(|e| e.to_string())?;
    let data: Vec<u8> = db
        .query_row(
            "SELECT file FROM data ORDER BY _id DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    parse::ghub_personal(std::str::from_utf8(&data).map_err(|e| e.to_string())?)
}

fn installed(relative: &str) -> Option<PathBuf> {
    ["ProgramW6432", "ProgramFiles", "ProgramFiles(x86)"]
        .iter()
        .filter_map(std::env::var_os)
        .map(|p| PathBuf::from(p).join(relative))
        .find(|p| p.is_file())
}

fn merge(catalog: &mut Catalog, source: &str, result: Result<Vec<Game>, String>) {
    match result {
        Ok(games) => {
            catalog.entries.retain(|g| g.source != source);
            for g in games {
                if !catalog.entries.iter().any(|old| old.id == g.id) {
                    catalog.entries.push(g);
                }
            }
        }
        Err(e) => catalog.warnings.push(format!(
            "{source}: {e}. Previously imported commands are kept."
        )),
    }
}

pub fn load(config: &Path, refresh: bool) -> Catalog {
    let cache = config.join(CACHE_FILE);
    let mut catalog = match std::fs::read_to_string(&cache) {
        Ok(s) => serde_json::from_str::<Catalog>(&s).unwrap_or_default(),
        Err(_) => Catalog::default(),
    };
    if !refresh && !catalog.entries.is_empty() {
        return catalog;
    }
    catalog.warnings.clear();
    let lgs = installed("Logitech Gaming Software/Resources/Profile/GameDatabase.xml");
    let ghub = installed("LGHUB/data/applications.json");
    for (source, path, is_lgs) in [("LGS stock", lgs, true), ("G HUB stock", ghub, false)] {
        if let Some(path) = path {
            let result = std::fs::read_to_string(path)
                .map_err(|e| e.to_string())
                .and_then(|s| {
                    if is_lgs {
                        parse::lgs_catalog(&s, source)
                    } else {
                        parse::ghub_stock(&s)
                    }
                });
            merge(&mut catalog, source, result);
        } else {
            catalog.warnings.push(format!(
                "{source} installation not found. Cached commands remain available."
            ));
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let local = PathBuf::from(local);
        let profiles = local.join("Logitech/Logitech Gaming Software/profiles");
        if profiles.is_dir() {
            // A malformed individual profile must not hide other personal profiles.
            match std::fs::read_dir(&profiles) {
                Ok(files) => {
                    for file in files
                        .flatten()
                        .map(|f| f.path())
                        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("xml")))
                    {
                        match std::fs::read_to_string(&file)
                            .map_err(|e| e.to_string())
                            .and_then(|s| parse::lgs_catalog(&s, "LGS personal"))
                        {
                            Ok(games) => {
                                for g in games {
                                    catalog.entries.retain(|old| old.id != g.id);
                                    catalog.entries.push(g);
                                }
                            }
                            Err(e) => catalog.warnings.push(format!(
                                "LGS personal {}: {e}",
                                file.file_name().unwrap_or_default().to_string_lossy()
                            )),
                        }
                    }
                }
                Err(e) => catalog.warnings.push(format!("LGS personal: {e}")),
            }
        }
        let settings = local.join("LGHUB/settings.db");
        if settings.is_file() {
            merge(&mut catalog, "G HUB personal", read_ghub(&settings));
        }
    }
    // Personal G HUB applications often store only an install folder. The stock
    // entry with the same game supplies executable rules when available.
    let rules: Vec<_> = catalog
        .entries
        .iter()
        .filter(|g| g.source == "G HUB stock")
        .map(|g| (g.name.clone(), g.profile.rules.clone()))
        .collect();
    for g in catalog
        .entries
        .iter_mut()
        .filter(|g| g.source == "G HUB personal" && g.profile.rules.is_empty())
    {
        if let Some((_, r)) = rules
            .iter()
            .find(|(name, _)| g.name.starts_with(&format!("{name} · ")))
        {
            g.profile.rules = r.clone();
        }
    }
    catalog.entries.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then(a.source.cmp(&b.source))
    });
    // Read-before-replace: a failed scan does not discard the existing cache.
    if !catalog.entries.is_empty() {
        let result = (|| -> Result<(), String> {
            std::fs::create_dir_all(config).map_err(|e| e.to_string())?;
            let bytes = serde_json::to_vec(&catalog).map_err(|e| e.to_string())?;
            let temp = config.join("game-commands.json.tmp");
            std::fs::write(&temp, bytes).map_err(|e| e.to_string())?;
            std::fs::rename(&temp, &cache).map_err(|e| e.to_string())
        })();
        if let Err(e) = result {
            catalog
                .warnings
                .push(format!("Could not cache commands: {e}"));
        }
    }
    catalog
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_current_wal_and_leaves_ghub_unchanged() {
        let dir = std::env::temp_dir().join(format!("gnexus-ghub-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.db");
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0; CREATE TABLE data(_id INTEGER PRIMARY KEY,file BLOB);").unwrap();
        let content=br#"{"profiles":{"profiles":[{"id":"p","applicationId":"g","name":"Mine","assignments":[]}]}}"#;
        db.execute("INSERT INTO data(file) VALUES(?)", [content.as_slice()])
            .unwrap();
        assert_eq!(read_ghub(&path).unwrap()[0].name, "Unknown game · Mine");
        let after: Vec<u8> = db
            .query_row("SELECT file FROM data", [], |r| r.get(0))
            .unwrap();
        assert_eq!(after, content);
        drop(db);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    #[ignore = "Reads installed catalogs and writes a sanitized catalog to the configured test directory"]
    fn installed_catalogs() {
        let dir = PathBuf::from(
            std::env::var_os("GNEXUS_CATALOG_TEST_DIR").expect("GNEXUS_CATALOG_TEST_DIR"),
        );
        let catalog = load(&dir, true);
        for source in ["LGS stock", "LGS personal", "G HUB stock", "G HUB personal"] {
            let entries: Vec<_> = catalog
                .entries
                .iter()
                .filter(|g| g.source == source)
                .collect();
            eprintln!(
                "{source}: {} profiles, {} commands, {} assignable",
                entries.len(),
                entries.iter().map(|g| g.commands.len()).sum::<usize>(),
                entries
                    .iter()
                    .flat_map(|g| &g.commands)
                    .filter(|c| c.action.is_some())
                    .count()
            );
            assert!(!entries.is_empty(), "missing {source}");
        }
        for g in &catalog.entries {
            g13_daemon::profiles::from_dto(g.profile.clone()).unwrap();
        }
        assert!(catalog.warnings.is_empty(), "{:?}", catalog.warnings);
    }
}
