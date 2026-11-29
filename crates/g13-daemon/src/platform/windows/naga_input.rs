//! Device-scoped reserved Naga triggers, delivered independently of legacy hooks.
use crate::keycode::KeyCode;
use std::{
    cell::RefCell,
    collections::BTreeSet,
    mem::size_of,
    ptr::null_mut,
    sync::mpsc,
    thread::JoinHandle,
};
use windows_sys::Win32::{
    Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM},
    System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
    UI::{
        Input::{
            GetRawInputData, GetRawInputDeviceInfoW, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER,
            RID_INPUT, RIDEV_INPUTSINK, RIDEV_REMOVE, RIDI_DEVICENAME, RIM_TYPEKEYBOARD,
            RegisterRawInputDevices,
        },
        WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageTime,
            GetMessageW, HWND_MESSAGE, MSG, PostThreadMessageW, RegisterClassW, TranslateMessage,
            UnregisterClassW, WM_INPUT, WM_QUIT, WNDCLASSW,
        },
    },
};

const KEYS: [KeyCode; 12] = [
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
fn key(vk: u16, flags: u16) -> Option<(KeyCode, bool)> {
    let index = vk.checked_sub(0x7c)? as usize;
    KEYS.get(index).copied().map(|key| (key, flags & 1 == 0))
}
struct Context {
    sources: BTreeSet<String>,
    output: crate::platform::NagaInput,
    held: BTreeSet<KeyCode>,
}
fn source_id(path: &str) -> String {
    // HIDAPI and Raw Input expose the same collection under different class
    // GUIDs (HID vs keyboard). Preserve the whole device/collection instance.
    let path = path.trim_end_matches('\0').to_ascii_lowercase();
    path.rsplit_once("#{")
        .map_or(path.clone(), |(instance, _)| instance.to_owned())
}
thread_local! { static CONTEXT: RefCell<Option<Context>> = const { RefCell::new(None) }; }
fn source(device: HANDLE) -> Option<String> {
    let mut name = [0u16; 1024];
    let mut len = name.len() as u32;
    if unsafe {
        GetRawInputDeviceInfoW(device, RIDI_DEVICENAME, name.as_mut_ptr().cast(), &mut len)
    } == u32::MAX
    {
        return None;
    }
    let name = &name[..(len as usize).min(name.len())];
    let end = name.iter().position(|c| *c == 0).unwrap_or(name.len());
    Some(source_id(&String::from_utf16_lossy(&name[..end])))
}
unsafe extern "system" fn window(hwnd: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if message == WM_INPUT {
        let mut input = RAWINPUT::default();
        let mut bytes = size_of::<RAWINPUT>() as u32;
        let read = unsafe {
            GetRawInputData(
                lp as _,
                RID_INPUT,
                (&mut input as *mut RAWINPUT).cast(),
                &mut bytes,
                size_of::<RAWINPUTHEADER>() as u32,
            )
        };
        if read != u32::MAX
            && read as usize
                >= size_of::<RAWINPUTHEADER>()
                    + size_of::<windows_sys::Win32::UI::Input::RAWKEYBOARD>()
            && input.header.dwType == RIM_TYPEKEYBOARD
        {
            let data = unsafe { input.data.keyboard };
            if let Some((key, down)) = key(data.VKey, data.Flags) {
                CONTEXT.with(|context| {
                    let mut context = context.borrow_mut();
                    if let Some(c) = context.as_mut()
                        && source(input.header.hDevice)
                            .is_some_and(|name| c.sources.contains(&name))
                    {
                        let fresh = if down {
                            c.held.insert(key)
                        } else {
                            c.held.remove(&key)
                        };
                        if fresh || !down {
                            (c.output)(key, down, unsafe { GetMessageTime() } as u32);
                        }
                    }
                });
            }
        }
    }
    unsafe { DefWindowProcW(hwnd, message, wp, lp) }
}
pub struct Input {
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}
impl Input {
    pub fn start(sources: Vec<String>, output: crate::platform::NagaInput) -> Result<Self, String> {
        if sources.is_empty() {
            return Err("No matching Naga keyboard collections".into());
        }
        let (ready, started) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("naga-triggers".into())
            .spawn(move || unsafe {
                let module = GetModuleHandleW(std::ptr::null());
                let class: Vec<u16> = "GNexusNagaTriggers\0".encode_utf16().collect();
                let definition = WNDCLASSW {
                    lpfnWndProc: Some(window),
                    hInstance: module,
                    lpszClassName: class.as_ptr(),
                    ..Default::default()
                };
                if RegisterClassW(&definition) == 0 {
                    let _ = ready.send(Err(std::io::Error::last_os_error().to_string()));
                    return;
                }
                let hwnd = CreateWindowExW(
                    0,
                    class.as_ptr(),
                    class.as_ptr(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    HWND_MESSAGE,
                    null_mut(),
                    module,
                    std::ptr::null(),
                );
                if hwnd.is_null() {
                    let _ = ready.send(Err(std::io::Error::last_os_error().to_string()));
                    UnregisterClassW(class.as_ptr(), module);
                    return;
                }
                let registration = RAWINPUTDEVICE {
                    usUsagePage: 1,
                    usUsage: 6,
                    dwFlags: RIDEV_INPUTSINK,
                    hwndTarget: hwnd,
                };
                if RegisterRawInputDevices(&registration, 1, size_of::<RAWINPUTDEVICE>() as u32)
                    == 0
                {
                    let _ = ready.send(Err(std::io::Error::last_os_error().to_string()));
                    DestroyWindow(hwnd);
                    UnregisterClassW(class.as_ptr(), module);
                    return;
                }
                CONTEXT.with(|c| {
                    *c.borrow_mut() = Some(Context {
                        sources: sources.into_iter().map(|s| source_id(&s)).collect(),
                        output,
                        held: BTreeSet::new(),
                    })
                });
                let _ = ready.send(Ok(GetCurrentThreadId()));
                let mut message = MSG::default();
                while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
                CONTEXT.with(|c| *c.borrow_mut() = None);
                let remove = RAWINPUTDEVICE {
                    dwFlags: RIDEV_REMOVE,
                    hwndTarget: null_mut(),
                    ..registration
                };
                RegisterRawInputDevices(&remove, 1, size_of::<RAWINPUTDEVICE>() as u32);
                DestroyWindow(hwnd);
                UnregisterClassW(class.as_ptr(), module);
            })
            .map_err(|e| e.to_string())?;
        match started.recv().map_err(|e| e.to_string())? {
            Ok(thread_id) => Ok(Self {
                thread_id,
                thread: Some(thread),
            }),
            Err(e) => {
                let _ = thread.join();
                Err(format!("Cannot watch Naga buttons: {e}"))
            }
        }
    }
    pub fn alive(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }
}
impl Drop for Input {
    fn drop(&mut self) {
        unsafe {
            PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0);
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn captured_naga_f13_and_release_decode_but_other_keys_do_not() {
        assert_eq!(key(0x7c, 0), Some((KeyCode::F13, true)));
        assert_eq!(key(0x7c, 1), Some((KeyCode::F13, false)));
        assert_eq!(key(0x87, 1), Some((KeyCode::F24, false)));
        for vk in [0, 0x31, 0x7b, 0x88, 0xff] {
            assert_eq!(key(vk, 0), None);
        }
    }
    #[test]
    fn hid_and_keyboard_class_paths_match_only_the_same_collection_instance() {
        let hid = r"\\?\HID#VID_1532&PID_00A7&MI_02#unit-a&0&0000#{hid-class}";
        let raw = r"\\?\hid#vid_1532&pid_00a7&mi_02#unit-a&0&0000#{keyboard-class}";
        assert_eq!(source_id(hid), source_id(raw));
        assert_ne!(source_id(hid), source_id(&raw.replace("unit-a", "unit-b")));
        assert_ne!(source_id(hid), source_id(&raw.replace("mi_02", "mi_01")));
        assert_ne!(source_id(hid), source_id(&raw.replace("00a7", "00a8")));
    }
}
