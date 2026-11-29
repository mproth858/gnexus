//! Macro recording with low-level hooks (`WH_KEYBOARD_LL`, `WH_MOUSE_LL`) on a
//! thread of their own, with a message loop. G Nexus's tagged output is ignored;
//! input forwarded by other software (e.g. remote sessions) is still captured.

use std::sync::Mutex;
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MAPVK_VK_TO_VSC_EX, MapVirtualKeyW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, KBDLLHOOKSTRUCT, LLKHF_EXTENDED, MSG, MSLLHOOKSTRUCT, PM_NOREMOVE,
    PeekMessageW, PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL,
    WH_MOUSE_LL, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP,
    WM_MOUSEWHEEL, WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
    WM_XBUTTONDOWN, WM_XBUTTONUP,
};

use crate::keycode::{KeyCode, MouseButton, WinKey};
use crate::platform::{InputRecorder, PlatformError, PlatformResult};
use crate::recording::Recorded;

/// The capture in progress (hook procedures have no context pointer).
static CAPTURE: Mutex<Option<Capture>> = Mutex::new(None);

pub(crate) fn is_recording() -> bool {
    CAPTURE.lock().is_ok_and(|c| c.is_some())
}

struct Capture {
    start: Instant,
    events: Vec<(Duration, Recorded)>,
}

fn push(e: Recorded) {
    if let Ok(mut c) = CAPTURE.lock()
        && let Some(c) = c.as_mut()
        && c.events.len() < 100_000
    {
        let t = c.start.elapsed();
        c.events.push((t, e));
    }
}

/// Key code for a hooked key: its scan code (with the E0 flag), else its virtual key.
pub(crate) fn key_of(k: &KBDLLHOOKSTRUCT) -> Option<KeyCode> {
    // Software-forwarded input may supply a virtual key without a scan code.
    // Resolve it using the current Windows layout; keep physical scan codes intact.
    let mapped = if k.scanCode == 0 {
        unsafe { MapVirtualKeyW(k.vkCode, MAPVK_VK_TO_VSC_EX) }
    } else {
        k.scanCode
    };
    let extended = k.flags & LLKHF_EXTENDED != 0 || mapped & 0xFF00 == 0xE000;
    let scan = (mapped & 0xFF) as u16;
    KeyCode::ALL
        .iter()
        .copied()
        .find(|c| matches!(c.win(), WinKey::Scan { code, extended: e } if code == scan && e == extended))
        .or_else(|| KeyCode::ALL.iter().copied().find(|c| matches!(c.win(), WinKey::Vk(v) if u32::from(v) == k.vkCode)))
}

#[cfg(test)]
mod function_key_tests {
    use super::*;
    #[test]
    fn reserved_function_keys_decode_with_zero_or_hardware_scan_codes() {
        let keys = [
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
        for (i, key) in keys.into_iter().enumerate() {
            let vk = 0x7c + i as u32;
            let event = KBDLLHOOKSTRUCT {
                vkCode: vk,
                ..Default::default()
            };
            let mapped = unsafe { MapVirtualKeyW(vk, MAPVK_VK_TO_VSC_EX) };
            assert_eq!(
                key_of(&event),
                Some(key),
                "VK {vk:02x} maps to scan {mapped:04x}"
            );
            let WinKey::Scan { code, .. } = key.win() else {
                panic!("Function key must have scan code")
            };
            assert_eq!(
                key_of(&KBDLLHOOKSTRUCT {
                    scanCode: code.into(),
                    ..event
                }),
                Some(key)
            );
        }
    }
}

fn record_key(k: &KBDLLHOOKSTRUCT, message: u32) -> Option<Recorded> {
    if k.dwExtraInfo == super::injector::INJECT_TAG {
        return None;
    }
    let down = match message {
        WM_KEYDOWN | WM_SYSKEYDOWN => true,
        WM_KEYUP | WM_SYSKEYUP => false,
        _ => return None,
    };
    key_of(k).map(|key| Recorded::Key(key, down))
}

unsafe extern "system" fn keyboard(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        // SAFETY: for WH_KEYBOARD_LL, lparam points to a KBDLLHOOKSTRUCT.
        let k = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        if let Some(event) = record_key(k, wparam as u32) {
            push(event);
        }
    }
    // SAFETY: passing the event on, as every hook must.
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

unsafe extern "system" fn mouse(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        // SAFETY: for WH_MOUSE_LL, lparam points to an MSLLHOOKSTRUCT.
        let m = unsafe { &*(lparam as *const MSLLHOOKSTRUCT) };
        if m.dwExtraInfo != super::injector::INJECT_TAG {
            let x = (m.mouseData >> 16) as u16;
            let xbutton = if x == 1 {
                MouseButton::Back
            } else {
                MouseButton::Forward
            };
            let e = match wparam as u32 {
                WM_LBUTTONDOWN => Some(Recorded::Mouse(MouseButton::Left, true)),
                WM_LBUTTONUP => Some(Recorded::Mouse(MouseButton::Left, false)),
                WM_RBUTTONDOWN => Some(Recorded::Mouse(MouseButton::Right, true)),
                WM_RBUTTONUP => Some(Recorded::Mouse(MouseButton::Right, false)),
                WM_MBUTTONDOWN => Some(Recorded::Mouse(MouseButton::Middle, true)),
                WM_MBUTTONUP => Some(Recorded::Mouse(MouseButton::Middle, false)),
                WM_XBUTTONDOWN => Some(Recorded::Mouse(xbutton, true)),
                WM_XBUTTONUP => Some(Recorded::Mouse(xbutton, false)),
                WM_MOUSEWHEEL => Some(Recorded::Wheel(i32::from(x as i16) / 120)),
                _ => None,
            };
            if let Some(e) = e {
                push(e);
            }
        }
    }
    // SAFETY: passing the event on, as every hook must.
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

pub struct HookRecorder {
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

pub fn start() -> PlatformResult<Box<dyn InputRecorder>> {
    {
        let mut c = CAPTURE
            .lock()
            .map_err(|_| PlatformError::Os("enregistrement : verrou".into()))?;
        if c.is_some() {
            return Err(PlatformError::Os(
                "A recording is already in progress".into(),
            ));
        }
        *c = Some(Capture {
            start: Instant::now(),
            events: Vec::new(),
        });
    }
    let (tx, rx) = mpsc::channel::<Result<u32, String>>();
    let thread = std::thread::Builder::new()
        .name("macro-record".into())
        .spawn(move || {
            // SAFETY: hooks are installed and removed on this thread, which pumps messages
            // until WM_QUIT (low-level hooks are called through this thread's message loop).
            unsafe {
                let module = GetModuleHandleW(std::ptr::null());
                let kb = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard), module, 0);
                let ms = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse), module, 0);
                if kb.is_null() || ms.is_null() {
                    let _ = tx.send(Err("Could not capture keyboard and mouse input".into()));
                } else {
                    let mut msg: MSG = std::mem::zeroed();
                    // Create the queue before announcing readiness, so an immediate
                    // STOP can reliably post WM_QUIT to this thread.
                    PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
                    let _ = tx.send(Ok(GetCurrentThreadId()));
                    while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {}
                }
                if !kb.is_null() {
                    UnhookWindowsHookEx(kb);
                }
                if !ms.is_null() {
                    UnhookWindowsHookEx(ms);
                }
            }
        })
        .map_err(|e| PlatformError::Os(e.to_string()))?;
    match rx.recv_timeout(Duration::from_secs(2)) {
        Ok(Ok(thread_id)) => Ok(Box::new(HookRecorder {
            thread_id,
            thread: Some(thread),
        })),
        other => {
            if let Ok(mut c) = CAPTURE.lock() {
                *c = None;
            }
            Err(PlatformError::Os(match other {
                Ok(Err(e)) => e,
                _ => "Keyboard input capture did not start".into(),
            }))
        }
    }
}

impl InputRecorder for HookRecorder {
    fn captured_count(&self) -> Option<usize> {
        CAPTURE
            .lock()
            .ok()
            .and_then(|c| c.as_ref().map(|c| c.events.len()))
    }
    fn stop(mut self: Box<Self>) -> Vec<(Duration, Recorded)> {
        // SAFETY: plain Win32 call to a thread we started.
        unsafe {
            PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0);
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        CAPTURE
            .lock()
            .ok()
            .and_then(|mut c| c.take())
            .map(|c| c.events)
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::LLKHF_INJECTED;

    #[test]
    fn ctrl_c_is_captured_when_forwarded_but_our_own_output_is_ignored() {
        let mut ctrl: KBDLLHOOKSTRUCT = unsafe { std::mem::zeroed() };
        ctrl.vkCode = 0xA2;
        ctrl.scanCode = 0x1D;
        let mut c: KBDLLHOOKSTRUCT = unsafe { std::mem::zeroed() };
        c.vkCode = 0x43;
        c.scanCode = 0x2E;
        for flags in [0, LLKHF_INJECTED] {
            ctrl.flags = flags;
            c.flags = flags;
            assert_eq!(
                record_key(&ctrl, WM_KEYDOWN),
                Some(Recorded::Key(KeyCode::LeftCtrl, true))
            );
            assert_eq!(
                record_key(&c, WM_KEYDOWN),
                Some(Recorded::Key(KeyCode::C, true))
            );
            assert_eq!(
                record_key(&c, WM_KEYUP),
                Some(Recorded::Key(KeyCode::C, false))
            );
            assert_eq!(
                record_key(&ctrl, WM_KEYUP),
                Some(Recorded::Key(KeyCode::LeftCtrl, false))
            );
        }
        c.dwExtraInfo = super::super::injector::INJECT_TAG;
        assert_eq!(record_key(&c, WM_KEYDOWN), None);
        assert_eq!(record_key(&c, WM_KEYUP), None);
    }

    #[test]
    fn forwarded_input_without_a_scan_code_is_resolved() {
        let mut c: KBDLLHOOKSTRUCT = unsafe { std::mem::zeroed() };
        c.vkCode = 0x43;
        c.flags = LLKHF_INJECTED;
        assert_eq!(
            record_key(&c, WM_KEYDOWN),
            Some(Recorded::Key(KeyCode::C, true))
        );
    }
}
