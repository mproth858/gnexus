//! Read-only Naga V2 Pro lighting-interface probe. No serials or input reports.
use g13_daemon::platform;
#[cfg(windows)]
#[path = "../platform/windows/naga_probe_input.rs"]
mod naga_input;
#[path = "../razer/protocol.rs"]
#[allow(dead_code)]
mod protocol;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(windows)]
    if std::env::args().any(|a| a == "--source-check") {
        return naga_input::source_check();
    }
    #[cfg(windows)]
    if let Some(stop) = std::env::args().skip_while(|a| a != "--raw-buttons").nth(1) {
        return naga_input::watch(std::path::PathBuf::from(stop));
    }
    #[cfg(windows)]
    if let Some(stop) = std::env::args()
        .skip_while(|a| a != "--trigger-until")
        .nth(1)
    {
        trigger::watch(Some(std::path::PathBuf::from(stop)));
        return Ok(());
    }
    #[cfg(windows)]
    if std::env::args().any(|a| a == "--trigger") {
        trigger::watch(None);
        return Ok(());
    }
    let api = hidapi::HidApi::new()?;
    if std::env::args().any(|a| a == "--control-state") {
        // Read only the active transport's firmware/mode/plate/DPI features.
        // No serials, settings writes, keyboard hooks or input-report reads.
        for pid in [protocol::WIRED, protocol::WIRELESS] {
            if let Some(info) = api.device_list().find(|i| {
                i.vendor_id() == 0x1532
                    && i.product_id() == pid
                    && i.interface_number() == 0
                    && i.usage_page() == 1
                    && i.usage() == 2
            }) {
                let dev = info.open_device(&api)?;
                let pause = std::time::Duration::from_millis(if pid == protocol::WIRELESS {
                    31
                } else {
                    15
                });
                let query = |request| protocol::exchange_delay(&dev, request, pause);
                let report = serde_json::json!({
                    "transport":if pid == protocol::WIRED {"USB"} else {"Wireless receiver"},
                    "firmware":query(protocol::firmware(0x1f)).map(|r|r[9..11].to_vec()),
                    "mode":query(protocol::mode()).map(|r|r[9..11].to_vec()),
                    "side_plate":query(protocol::side_plate()).map(|r|r[9]),
                    "dpi":query(protocol::dpi()).and_then(|r|protocol::read_dpi(&r)),
                    "stages":query(protocol::stages()).map(|r|r[9..47].to_vec()),
                    "stored_stages":query(protocol::stored_stages()).map(|r|r[9..47].to_vec()),
                    "wheel_click":query(protocol::button(3)).and_then(|r|protocol::read_button(3,&r)),
                });
                println!("{}", serde_json::to_string_pretty(&report)?);
                return Ok(());
            }
        }
        return Err("No Naga V2 Pro control interface found".into());
    }
    if std::env::args().any(|a| a == "--descriptors") {
        for info in api.device_list().filter(|i| {
            i.vendor_id() == 0x1532
                && [protocol::WIRED, protocol::WIRELESS].contains(&i.product_id())
        }) {
            let descriptor = info
                .open_device(&api)
                .map_err(|e| e.to_string())
                .and_then(|dev| {
                    let mut bytes = [0; 4096];
                    dev.get_report_descriptor(&mut bytes)
                        .map(|n| bytes[..n].to_vec())
                        .map_err(|e| e.to_string())
                });
            println!(
                "pid={:04x} interface={} usage={:04x}/{:04x} descriptor={descriptor:?}",
                info.product_id(),
                info.interface_number(),
                info.usage_page(),
                info.usage()
            );
        }
        return Ok(());
    }
    if std::env::args().any(|a| a == "--events") {
        return events(&api);
    }
    let mut rows = Vec::new();
    for info in api.device_list().filter(|i| {
        i.vendor_id() == 0x1532 && [protocol::WIRED, protocol::WIRELESS].contains(&i.product_id())
    }) {
        let mut row = serde_json::json!({"pid":format!("{:04x}",info.product_id()),"interface":info.interface_number(),"usage_page":info.usage_page(),"usage":info.usage()});
        if info.interface_number() == 0 && info.usage_page() == 1 && info.usage() == 2 {
            match info.open_device(&api) {
                Ok(dev) => {
                    let mut replies = Vec::new();
                    for transaction in [0x1f, 0x3f] {
                        let fw = protocol::exchange(&dev, protocol::firmware(transaction));
                        replies.push(serde_json::json!({"transaction":transaction,"firmware":fw.as_ref().map(|p| &p[1..16]).map_err(|e|e.clone())}));
                        if fw.is_ok() {
                            row["zones"] = serde_json::json!([0,1,4,5].map(|zone| serde_json::json!({"zone":zone,
                                "effect":protocol::exchange(&dev, protocol::effect(transaction, zone)).map(|p|p[1..25].to_vec()),
                                "brightness":protocol::exchange(&dev, protocol::brightness(transaction, zone)).map(|p|p[1..16].to_vec())})));
                            break;
                        }
                    }
                    row["replies"] = serde_json::json!(replies);
                }
                Err(e) => row["error"] = serde_json::json!(e.to_string()),
            }
        }
        rows.push(row);
    }
    println!("{}", serde_json::to_string_pretty(&rows)?);
    Ok(())
}

#[cfg(windows)]
mod trigger {
    use windows_sys::Win32::{
        Foundation::{LPARAM, LRESULT, WPARAM},
        System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
        UI::WindowsAndMessaging::{
            CallNextHookEx, GetMessageW, KBDLLHOOKSTRUCT, MSG, PM_NOREMOVE, PeekMessageW,
            PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_QUIT,
        },
    };
    unsafe extern "system" fn hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if code >= 0 {
            let key = unsafe { &*(lp as *const KBDLLHOOKSTRUCT) };
            // Only test-button candidates: stock 1/2 and reserved function keys. Never
            // record text, clipboard contents or suppress/inject any input.
            if [0x31, 0x32, 0x61, 0x62].contains(&key.vkCode) || (0x7c..=0x87).contains(&key.vkCode)
            {
                println!(
                    "trigger vk={:02x} scan={:02x} flags={:02x} time={} extra={:x} message={wp:04x}",
                    key.vkCode, key.scanCode, key.flags, key.time, key.dwExtraInfo
                );
            }
        }
        unsafe { CallNextHookEx(std::ptr::null_mut(), code, wp, lp) }
    }
    pub fn watch(stop: Option<std::path::PathBuf>) {
        unsafe {
            let mut msg: MSG = std::mem::zeroed();
            PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
            let handle = SetWindowsHookExW(
                WH_KEYBOARD_LL,
                Some(hook),
                GetModuleHandleW(std::ptr::null()),
                0,
            );
            assert!(!handle.is_null(), "Cannot observe test input");
            let id = GetCurrentThreadId();
            if let Some(stop) = stop {
                std::thread::spawn(move || {
                    while !stop.exists() {
                        std::thread::sleep(std::time::Duration::from_millis(200));
                    }
                    PostThreadMessageW(id, WM_QUIT, 0, 0);
                });
            } else {
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(900));
                    PostThreadMessageW(id, WM_QUIT, 0, 0);
                });
            }
            std::thread::spawn(move || {
                let mut line = String::new();
                if std::io::stdin().read_line(&mut line).is_ok_and(|n| n > 0) {
                    PostThreadMessageW(id, WM_QUIT, 0, 0);
                }
            });
            println!(
                "Ready: observing test keys 1/2 and F13-F24; stop-file mode waits until explicitly stopped. No input is changed."
            );
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {}
            UnhookWindowsHookEx(handle);
        }
    }
}

/// Read-only event diagnostics: no feature transactions or keyboard/pointer data.
fn events(api: &hidapi::HidApi) -> Result<(), Box<dyn std::error::Error>> {
    let mut inputs = Vec::new();
    for pid in [protocol::WIRED, protocol::WIRELESS] {
        let control = api
            .device_list()
            .find(|i| {
                i.vendor_id() == 0x1532
                    && i.product_id() == pid
                    && i.interface_number() == 0
                    && i.usage_page() == 1
                    && i.usage() == 2
            })
            .and_then(|i| i.open_device(api).ok());
        #[cfg(windows)]
        let container = control.as_ref().and_then(|d| d.get_container_id().ok());
        for (index, info) in api
            .device_list()
            .filter(|i| {
                i.vendor_id() == 0x1532
                    && i.product_id() == pid
                    && i.usage_page() == 1
                    && i.usage() == 0
            })
            .enumerate()
        {
            match info.open_device(api) {
                Ok(dev) => {
                    #[cfg(windows)]
                    let matches = container.zip(dev.get_container_id().ok()).map(|(a, b)| {
                        (a.data1, a.data2, a.data3, a.data4) == (b.data1, b.data2, b.data3, b.data4)
                    });
                    #[cfg(not(windows))]
                    let matches: Option<bool> = None;
                    let mut descriptor = [0; 4096];
                    let desc = dev
                        .get_report_descriptor(&mut descriptor)
                        .map(|n| descriptor[..n].to_vec());
                    println!(
                        "pid={pid:04x} input={index} interface={} same_container={matches:?} descriptor={desc:?}",
                        info.interface_number()
                    );
                    inputs.push((pid, index, dev));
                }
                Err(error) => println!("pid={pid:04x} input={index} open error: {error}"),
            }
        }
        drop(control);
    }
    let end = std::time::Instant::now() + std::time::Duration::from_secs(120);
    while std::time::Instant::now() < end {
        inputs.retain(|(pid, index, input)| {
            let mut buf = [0; 64];
            match input.read_timeout(&mut buf, 0) {
                Ok(0) => (),
                Ok(n) => {
                    if let Some(dpi) = protocol::dpi_notification(&buf[..n]) {
                        println!("pid={pid:04x} input={index} DPI={dpi:?}");
                    } else if n >= 6 && buf[..2] == [5, 2] {
                        println!("pid={pid:04x} input={index} raw DPI bytes={:?}", &buf[..6]);
                    } else if n >= 2 && buf[0] == 5 {
                        println!(
                            "pid={pid:04x} input={index} status kind={:02x} len={n}",
                            buf[1]
                        );
                    }
                }
                Err(error) => {
                    println!("pid={pid:04x} input={index} read error: {error}");
                    return false;
                }
            }
            true
        });
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    println!(
        "Event diagnostics completed, readable collections={}",
        inputs.len()
    );
    Ok(())
}
