//! Share immutable HID descriptors, never open device handles. The Windows
//! hidapi backend fetches USB strings for every collection during enumeration.
//! Repeating this per worker can stall unrelated devices on the same hub.
use hidapi::{HidApi, HidResult};
use std::{
    ops::Deref,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use windows_sys::Win32::Devices::{
    DeviceAndDriverInstallation::{
        CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_Get_Device_Interface_List_SizeW,
        CM_Get_Device_Interface_ListW, CR_BUFFER_SMALL, CR_SUCCESS,
    },
    HumanInterfaceDevice::GUID_DEVINTERFACE_HID,
};

type Paths = Vec<Vec<u16>>;

fn normalize(list: &[u16]) -> Paths {
    let mut paths: Paths = list.split(|&c| c == 0).take_while(|s| !s.is_empty())
        .map(<[u16]>::to_vec).collect();
    paths.sort_unstable();
    paths
}

// Configuration Manager reads the list of present interfaces without
// opening the keyboard, querying USB strings or sending feature reports.
fn paths() -> Option<Paths> {
    let class = &GUID_DEVINTERFACE_HID;
    let flags = CM_GET_DEVICE_INTERFACE_LIST_PRESENT;
    for _ in 0..3 {
        let mut size = 0;
        // SAFETY: size is writable, class is a valid GUID, null means all devices.
        let rc = unsafe {
            CM_Get_Device_Interface_List_SizeW(&mut size, class, std::ptr::null(), flags)
        };
        if rc != CR_SUCCESS || size == 0 {
            return None;
        }
        let mut list = vec![0u16; size as usize];
        // SAFETY: size is in UTF-16 units, exactly matching the allocated buffer.
        let rc = unsafe {
            CM_Get_Device_Interface_ListW(class, std::ptr::null(), list.as_mut_ptr(), size, flags)
        };
        match rc {
            CR_SUCCESS => return Some(normalize(&list)),
            CR_BUFFER_SMALL => continue, // hotplug between the two calls
            _ => return None,
        }
    }
    None
}

struct Snapshot {
    api: Arc<HidApi>,
    paths: Option<Paths>,
    checked: Instant,
    scanned: Instant,
}

static SHARED: Mutex<Option<Snapshot>> = Mutex::new(None);

fn rescan(previous: &Option<Paths>, current: &Option<Paths>, age: Duration) -> bool {
    match (previous, current) {
        (Some(old), Some(new)) => old != new,
        (None, Some(_)) => true,
        (_, None) => age >= Duration::from_secs(5),
    }
}

fn inventory(cache: &mut Option<Snapshot>) -> HidResult<Arc<HidApi>> {
    if let Some(s) = cache
        && s.checked.elapsed() < Duration::from_millis(500)
    {
        return Ok(s.api.clone());
    }
    let current = paths();
    if let Some(s) = cache {
        s.checked = Instant::now();
        if !rescan(&s.paths, &current, s.scanned.elapsed()) {
            return Ok(s.api.clone());
        }
    }
    let start = Instant::now();
    let api = Arc::new(HidApi::new()?);
    let now = Instant::now();
    log::info!("HID inventory: {} collections in {} ms", api.device_list().count(),
        start.elapsed().as_millis());
    *cache = Some(Snapshot { api: api.clone(), paths: current, checked: now, scanned: now });
    Ok(api)
}

pub(crate) struct Inventory(Arc<HidApi>);

impl Inventory {
    pub(crate) fn new() -> HidResult<Self> {
        inventory(&mut SHARED.lock().unwrap()).map(Self)
    }

    pub(crate) fn refresh_devices(&mut self) -> HidResult<()> {
        // Another worker may be scanning after a hotplug. Keep the previous
        // snapshot for this poll instead of blocking every input worker.
        if let Ok(mut cache) = SHARED.try_lock() {
            self.0 = inventory(&mut cache)?;
        }
        Ok(())
    }
}

impl Deref for Inventory {
    type Target = HidApi;
    fn deref(&self) -> &HidApi { &self.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enumeration_tracks_hotplug_without_requerying_unchanged_devices() {
        let old = Some(normalize(&[1, 2, 0, 3, 0, 0]));
        let reordered = Some(normalize(&[3, 0, 1, 2, 0, 0]));
        assert!(!rescan(&old, &reordered, Duration::from_secs(3600)));
        let removed = Some(normalize(&[3, 0, 0]));
        assert!(rescan(&old, &removed, Duration::ZERO));
        assert!(rescan(&removed, &old, Duration::ZERO));
        assert!(!rescan(&old, &None, Duration::ZERO));
        assert!(rescan(&old, &None, Duration::from_secs(5)));
        assert!(rescan(&None, &old, Duration::ZERO));
    }
}
