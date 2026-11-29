//! Diagnostic-only Raw Input observer. No input injection or HID writes.
//! Records only keyboard events originating from a Naga V2 Pro transport.
use std::{mem::size_of, path::PathBuf, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM},
    System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
    UI::{
        Input::{
            GetRawInputData, GetRawInputDeviceInfoW, GetRawInputDeviceList, RAWINPUT,
            RAWINPUTDEVICE, RAWINPUTDEVICELIST, RAWINPUTHEADER, RID_INPUT, RIDEV_INPUTSINK,
            RIDEV_REMOVE, RIDI_DEVICENAME, RIM_TYPEKEYBOARD, RegisterRawInputDevices,
        },
        WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
            HWND_MESSAGE, MSG, PostThreadMessageW, RegisterClassW, TranslateMessage,
            UnregisterClassW, WM_INPUT, WM_QUIT, WNDCLASSW,
        },
    },
};

fn naga(device: HANDLE) -> Option<(bool, bool)> {
    let mut name = [0u16; 1024];
    let mut len = name.len() as u32;
    if unsafe {
        GetRawInputDeviceInfoW(device, RIDI_DEVICENAME, name.as_mut_ptr().cast(), &mut len)
    } == u32::MAX
    {
        return None;
    }
    let name =
        String::from_utf16_lossy(&name[..(len as usize).min(name.len())]).to_ascii_lowercase();
    if !name.contains("vid_1532") {
        return None;
    }
    let wired = name.contains("pid_00a7");
    (wired || name.contains("pid_00a8")).then_some((wired, name.contains("mi_02")))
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
            && let Some((wired, boot)) = naga(input.header.hDevice)
        {
            let key = unsafe { input.data.keyboard };
            println!(
                "Naga {} {} vk={:02x} scan={:02x} flags={:02x} {}",
                if wired { "USB" } else { "receiver" },
                if boot { "boot" } else { "extended" },
                key.VKey,
                key.MakeCode,
                key.Flags,
                if key.Flags & 1 == 0 { "down" } else { "up" }
            );
        }
    }
    unsafe { DefWindowProcW(hwnd, message, wp, lp) }
}

pub fn watch(stop: PathBuf) -> Result<(), Box<dyn std::error::Error>> {
    unsafe {
        let module = GetModuleHandleW(std::ptr::null());
        let class: Vec<u16> = "GNexusNagaInputProbe\0".encode_utf16().collect();
        let definition = WNDCLASSW {
            lpfnWndProc: Some(window),
            hInstance: module,
            lpszClassName: class.as_ptr(),
            ..Default::default()
        };
        if RegisterClassW(&definition) == 0 {
            return Err(std::io::Error::last_os_error().into());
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
            return Err(std::io::Error::last_os_error().into());
        }
        let registration = RAWINPUTDEVICE {
            usUsagePage: 1,
            usUsage: 6,
            dwFlags: RIDEV_INPUTSINK,
            hwndTarget: hwnd,
        };
        if RegisterRawInputDevices(&registration, 1, size_of::<RAWINPUTDEVICE>() as u32) == 0 {
            DestroyWindow(hwnd);
            return Err(std::io::Error::last_os_error().into());
        }
        let mut count = 0;
        GetRawInputDeviceList(
            null_mut(),
            &mut count,
            size_of::<RAWINPUTDEVICELIST>() as u32,
        );
        let mut devices = vec![RAWINPUTDEVICELIST::default(); count as usize];
        if GetRawInputDeviceList(
            devices.as_mut_ptr(),
            &mut count,
            size_of::<RAWINPUTDEVICELIST>() as u32,
        ) == u32::MAX
        {
            return Err(std::io::Error::last_os_error().into());
        }
        let nagas = devices
            .iter()
            .take(count as usize)
            .filter(|d| d.dwType == RIM_TYPEKEYBOARD && naga(d.hDevice).is_some())
            .count();
        let id = GetCurrentThreadId();
        std::thread::spawn(move || {
            while !stop.exists() {
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            PostThreadMessageW(id, WM_QUIT, 0, 0);
        });
        println!(
            "Ready: {nagas} Naga keyboard collections. Waiting until explicitly stopped; other keyboards are ignored."
        );
        let mut message = MSG::default();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        let remove = RAWINPUTDEVICE {
            dwFlags: RIDEV_REMOVE,
            hwndTarget: null_mut(),
            ..registration
        };
        RegisterRawInputDevices(&remove, 1, size_of::<RAWINPUTDEVICE>() as u32);
        DestroyWindow(hwnd);
        UnregisterClassW(class.as_ptr(), module);
        println!("Naga input observer stopped.");
    }
    Ok(())
}

pub fn source_check() -> Result<(), Box<dyn std::error::Error>> {
    let api = hidapi::HidApi::new()?;
    let canonical = |s: &str| {
        s.to_ascii_lowercase()
            .split("#{")
            .next()
            .unwrap_or("")
            .to_owned()
    };
    let paths: std::collections::BTreeSet<_> = api
        .device_list()
        .filter(|i| {
            i.vendor_id() == 0x1532
                && [0x00a7, 0x00a8].contains(&i.product_id())
                && i.usage_page() == 1
                && i.usage() == 6
        })
        .map(|i| canonical(&i.path().to_string_lossy()))
        .collect();
    unsafe {
        let mut count = 0;
        GetRawInputDeviceList(
            null_mut(),
            &mut count,
            size_of::<RAWINPUTDEVICELIST>() as u32,
        );
        let mut devices = vec![RAWINPUTDEVICELIST::default(); count as usize];
        if GetRawInputDeviceList(
            devices.as_mut_ptr(),
            &mut count,
            size_of::<RAWINPUTDEVICELIST>() as u32,
        ) == u32::MAX
        {
            return Err(std::io::Error::last_os_error().into());
        }
        for d in devices
            .iter()
            .take(count as usize)
            .filter(|d| d.dwType == RIM_TYPEKEYBOARD)
        {
            if let Some((wired, boot)) = naga(d.hDevice) {
                let mut name = [0u16; 1024];
                let mut len = name.len() as u32;
                GetRawInputDeviceInfoW(
                    d.hDevice,
                    RIDI_DEVICENAME,
                    name.as_mut_ptr().cast(),
                    &mut len,
                );
                let name = &name[..(len as usize).min(name.len())];
                let end = name.iter().position(|c| *c == 0).unwrap_or(name.len());
                let matched = paths.contains(&canonical(&String::from_utf16_lossy(&name[..end])));
                println!(
                    "Naga {} {} collection: HIDAPI/Raw Input instance match={matched}",
                    if wired { "USB" } else { "receiver" },
                    if boot { "boot" } else { "extended" }
                );
                if !matched {
                    return Err("Device collection path mismatch".into());
                }
            }
        }
    }
    Ok(())
}
