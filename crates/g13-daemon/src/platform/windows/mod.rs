//! Native Windows back-ends (Win32 via `windows-sys`).

pub mod audio;
pub mod elevate;
pub mod foreground;
pub mod gamepad;
pub(super) mod hid_reports;
pub(super) mod hid_inventory;
pub mod injector;
pub mod media;
pub(crate) mod naga_input;
pub mod recorder;
pub mod remapper;

/// Serialize the single-instance plug-in's registration of its Windows mutex
/// and forwarding window. Another process can otherwise see the mutex before
/// the window exists and fall through as a second primary. Release before the
/// event loop starts so later launches can immediately forward to that window.
pub fn lock_gui_startup() -> std::io::Result<impl Drop> {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0},
        System::Threading::{CreateMutexW, INFINITE, ReleaseMutex, WaitForSingleObject},
    };
    struct Guard(HANDLE);
    impl Drop for Guard {
        fn drop(&mut self) {
            // The guard stays on the acquiring thread (HANDLE is a raw pointer).
            unsafe { ReleaseMutex(self.0); CloseHandle(self.0); }
        }
    }
    let name = windows_sys::w!("Local\\org.g13.studio-startup");
    // SAFETY: use the default security descriptor and a static wide name.
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name) };
    if handle.is_null() {
        return Err(std::io::Error::last_os_error());
    }
    match unsafe { WaitForSingleObject(handle, INFINITE) } {
        WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Guard(handle)),
        _ => {
            let error = std::io::Error::last_os_error();
            unsafe { CloseHandle(handle); }
            Err(error)
        }
    }
}

/// Run this process at high priority. A game that keeps every core busy made Windows
/// hold back the G13 threads at normal priority: keys waited 6 ms in the median and
/// over 60 ms one time in ten (up to 0.7 s); at high priority, 0.3 ms and 0.5 ms
/// (measured in game). G Nexus itself uses well under 1 % of the CPU.
pub fn raise_priority() {
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, HIGH_PRIORITY_CLASS, SetPriorityClass,
    };
    // SAFETY: the pseudo-handle of the current process needs no closing.
    if unsafe { SetPriorityClass(GetCurrentProcess(), HIGH_PRIORITY_CLASS) } == 0 {
        log::warn!("could not raise the process priority");
    }
}

pub mod temperatures;
pub fn idle_time() -> Option<std::time::Duration> {
    use windows_sys::Win32::{
        System::SystemInformation::GetTickCount,
        UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO},
    };
    let mut info = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: the structure is initialized and writable; tick counts share the
    // same wrapping millisecond clock (including after 49.7 days of uptime).
    unsafe {
        (GetLastInputInfo(&mut info) != 0).then(|| {
            std::time::Duration::from_millis(u64::from(GetTickCount().wrapping_sub(info.dwTime)))
        })
    }
}
mod aida64;
