//! `SendInput`-based keyboard / mouse injection.
//!
//! Keys are sent as **scan codes** (`KEYEVENTF_SCANCODE`) so that games using
//! DirectInput / Raw Input see them, and so the active layout (AZERTY…) is
//! honoured. Media keys and Pause use virtual-key codes. Num Lock also needs
//! an explicit virtual key: Windows misidentifies an injected E0 45 scan code.
//!
//! Limitation (Windows UIPI): events are silently dropped when the focused
//! window belongs to an elevated (administrator) process and `g13d` is not
//! elevated itself.

use std::io;
use std::mem::size_of;

use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE,
    MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL, MOUSEEVENTF_XDOWN,
    MOUSEEVENTF_XUP, MOUSEINPUT, GetAsyncKeyState, GetKeyState, SendInput,
    VK_CONTROL, VK_LWIN, VK_MENU, VK_NUMLOCK, VK_RWIN, VK_SHIFT,
};

use super::gamepad::VigemPad;
use crate::keycode::{KeyCode, MouseButton, WinKey};
use crate::platform::{GamepadState, InputInjector, PlatformError, PlatformResult};

/// Value stored in `dwExtraInfo` of every injected event ("G13D"), so that a
/// low-level hook (macro recorder) can recognise and ignore our own output.
pub const INJECT_TAG: usize = 0x4731_3344;

const WHEEL_DELTA: i32 = 120;
const XBUTTON1: u32 = 0x0001;
const XBUTTON2: u32 = 0x0002;

/// Keyboard / mouse through `SendInput`, gamepad through ViGEmBus.
#[derive(Debug, Default)]
pub struct SendInputInjector {
    pad: VigemPad,
}

impl SendInputInjector {
    pub fn new() -> Self {
        Self::default()
    }
}

fn keyboard_input(key: KeyCode, down: bool) -> INPUT {
    let up_flag = if down { 0 } else { KEYEVENTF_KEYUP };
    let (w_vk, w_scan, flags) = if key == KeyCode::NumLock {
        // Match the physical Num Lock event's virtual key, scan code and E0
        // flag. SCANCODE would make Windows ignore VK_NUMLOCK and misidentify it.
        (VK_NUMLOCK, 0x45, KEYEVENTF_EXTENDEDKEY | up_flag)
    } else { match key.win() {
        WinKey::Scan { code, extended } => {
            let ext = if extended { KEYEVENTF_EXTENDEDKEY } else { 0 };
            (0, code, KEYEVENTF_SCANCODE | ext | up_flag)
        }
        WinKey::Vk(vk) => (vk, 0, up_flag),
    }};
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: w_vk,
                wScan: w_scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: INJECT_TAG,
            },
        },
    }
}

fn mouse_input(dx: i32, dy: i32, data: u32, flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: data,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: INJECT_TAG,
            },
        },
    }
}

fn send(inputs: &[INPUT]) -> PlatformResult {
    // SAFETY: `inputs` is a valid slice of initialised INPUT structs and the
    // size argument matches the struct layout from windows-sys.
    let sent = unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            size_of::<INPUT>() as i32,
        )
    };
    if sent as usize == inputs.len() {
        Ok(())
    } else {
        Err(PlatformError::Os(format!(
            "SendInput injected {sent}/{} events: {}",
            inputs.len(),
            io::Error::last_os_error()
        )))
    }
}

pub(crate) fn num_lock_keys_free() -> bool {
    [VK_NUMLOCK, VK_MENU, VK_CONTROL, VK_SHIFT, VK_LWIN, VK_RWIN]
        .into_iter()
        // SAFETY: query only the high (currently held) bit of valid virtual keys.
        .all(|vk| unsafe { GetAsyncKeyState(i32::from(vk)) >= 0 })
}

fn needs_num_lock(state: i16) -> bool {
    state >= 0 && state & 1 == 0
}

pub(crate) fn ensure_num_lock(still_default: impl FnOnce() -> bool + Send + 'static) {
    // GetKeyState is relative to a thread's input queue. Use a fresh queue
    // for this one check, independent of the engine's previous focus changes.
    let worker = std::thread::Builder::new().name("num-lock".into()).spawn(move || {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, MSG, PM_NOREMOVE, PeekMessageW,
        };
        // SAFETY: PeekMessage creates the thread queue with a valid output
        // buffer. No messages are removed or dispatched by us.
        let state = unsafe {
            let mut msg: MSG = std::mem::zeroed();
            PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
            if GetForegroundWindow().is_null() {
                return;
            }
            GetKeyState(i32::from(VK_NUMLOCK))
        };
        if !needs_num_lock(state) || !num_lock_keys_free() || !still_default() {
            return;
        }
        let tap = [keyboard_input(KeyCode::NumLock, true), keyboard_input(KeyCode::NumLock, false)];
        // SAFETY: tap contains two initialized INPUTs. Send the pair together
        // and release separately only if Windows accepted just the down edge.
        match unsafe { SendInput(2, tap.as_ptr(), size_of::<INPUT>() as i32) } {
            2 => log::info!("Enabled Num Lock on return to the default profile"),
            1 => {
                if let Err(e) = send(&tap[1..]) {
                    log::warn!("Could not release Num Lock: {e}");
                }
            }
            _ => log::warn!("Windows rejected the Num Lock change"),
        }
    });
    if let Err(e) = worker {
        log::warn!("Could not check Num Lock: {e}");
    }
}

impl InputInjector for SendInputInjector {
    fn key(&self, key: KeyCode, down: bool) -> PlatformResult {
        send(&[keyboard_input(key, down)])
    }

    fn mouse_button(&self, button: MouseButton, down: bool) -> PlatformResult {
        let (flags, data) = match (button, down) {
            (MouseButton::Left, true) => (MOUSEEVENTF_LEFTDOWN, 0),
            (MouseButton::Left, false) => (MOUSEEVENTF_LEFTUP, 0),
            (MouseButton::Right, true) => (MOUSEEVENTF_RIGHTDOWN, 0),
            (MouseButton::Right, false) => (MOUSEEVENTF_RIGHTUP, 0),
            (MouseButton::Middle, true) => (MOUSEEVENTF_MIDDLEDOWN, 0),
            (MouseButton::Middle, false) => (MOUSEEVENTF_MIDDLEUP, 0),
            (MouseButton::Back, true) => (MOUSEEVENTF_XDOWN, XBUTTON1),
            (MouseButton::Back, false) => (MOUSEEVENTF_XUP, XBUTTON1),
            (MouseButton::Forward, true) => (MOUSEEVENTF_XDOWN, XBUTTON2),
            (MouseButton::Forward, false) => (MOUSEEVENTF_XUP, XBUTTON2),
        };
        send(&[mouse_input(0, 0, data, flags)])
    }

    fn mouse_wheel(&self, delta: i32, horizontal: bool) -> PlatformResult {
        let flags = if horizontal {
            MOUSEEVENTF_HWHEEL
        } else {
            MOUSEEVENTF_WHEEL
        };
        // mouseData is a DWORD interpreted as signed by Windows.
        let data = delta.saturating_mul(WHEEL_DELTA) as u32;
        send(&[mouse_input(0, 0, data, flags)])
    }

    fn mouse_move(&self, dx: i32, dy: i32) -> PlatformResult {
        if dx == 0 && dy == 0 {
            return Ok(());
        }
        send(&[mouse_input(dx, dy, 0, MOUSEEVENTF_MOVE)])
    }

    fn gamepad(&self, state: &GamepadState) -> PlatformResult {
        self.pad.update(state)
    }

    fn gamepad_unplug(&self) -> PlatformResult {
        self.pad.unplug()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_off_and_released_num_lock_needs_a_tap() {
        assert!(needs_num_lock(0));
        assert!(!needs_num_lock(1));
        assert!(!needs_num_lock(i16::MIN));
        assert!(!needs_num_lock(i16::MIN | 1));
    }

    #[test]
    fn num_lock_has_an_explicit_identity_on_press_and_release() {
        for down in [true, false] {
            let event = keyboard_input(KeyCode::NumLock, down);
            // SAFETY: keyboard_input creates the ki member of the INPUT union.
            let ki = unsafe { event.Anonymous.ki };
            assert_eq!(ki.wVk, VK_NUMLOCK);
            assert_eq!(ki.wScan, 0x45);
            assert_eq!(ki.dwFlags, KEYEVENTF_EXTENDEDKEY | if down { 0 } else { KEYEVENTF_KEYUP });
            assert_eq!(ki.dwExtraInfo, INJECT_TAG);
        }
        let normal = unsafe { keyboard_input(KeyCode::Digit7, true).Anonymous.ki };
        assert_eq!(normal.dwFlags, KEYEVENTF_SCANCODE);
        assert_eq!(normal.wScan, 0x08);
    }
}
