//! Windows routes HID reports by top-level collection, even when a short
//! HID++ request gets a long reply. Pair only handles on the same USB device.
use hidapi::{DeviceInfo, HidApi, HidDevice};

/// Metadata-only matching. Raw Input delivers keyboard events without opening
/// a keyboard for input reads; exact collection paths keep other units out.
pub fn naga_keyboards(api: &HidApi, control: &HidDevice, pid: u16) -> Vec<String> {
    let Ok(container) = control.get_container_id() else {
        return Vec::new();
    };
    let id = (
        container.data1,
        container.data2,
        container.data3,
        container.data4,
    );
    if id == (0, 0, 0, [0; 8]) {
        return Vec::new();
    }
    api.device_list()
        .filter(|i| {
            i.vendor_id() == 0x1532
                && i.product_id() == pid
                && i.usage_page() == 1
                && i.usage() == 6
        })
        .filter_map(|i| {
            let dev = i.open_device(api).ok()?;
            let other = dev.get_container_id().ok()?;
            (id == (other.data1, other.data2, other.data3, other.data4))
                .then(|| i.path().to_string_lossy().to_ascii_lowercase())
        })
        .collect()
}

/// Native Naga status events arrive on separate, readable top-level collections.
/// Never open the keyboard or pointer input collections, or a different unit's
/// event stream (including the simultaneously attached wireless receiver).
pub fn naga_notifications(api: &HidApi, control: &HidDevice, pid: u16) -> Vec<HidDevice> {
    let Ok(container) = control.get_container_id() else {
        return Vec::new();
    };
    let id = (
        container.data1,
        container.data2,
        container.data3,
        container.data4,
    );
    if id == (0, 0, 0, [0; 8]) {
        return Vec::new();
    }
    let inputs: Vec<_> = api
        .device_list()
        .filter(|info| {
            info.vendor_id() == 0x1532
                && info.product_id() == pid
                && info.interface_number() == 1
                && info.usage_page() == 1
                && info.usage() == 0
        })
        .filter_map(|info| {
            let input = info.open_device(api).ok()?;
            let other = input.get_container_id().ok()?;
            (id == (other.data1, other.data2, other.data3, other.data4)).then_some(input)
        })
        .collect();
    if !inputs.is_empty() {
        log::info!(
            "Naga DPI notification collections opened: {} (PID {pid:04x})",
            inputs.len()
        );
    }
    inputs
}

pub fn microphone_long_report(
    api: &HidApi,
    info: &DeviceInfo,
    short: &HidDevice,
) -> Result<HidDevice, String> {
    if info.usage() != 0x0701 {
        return Err("Not the microphone short-report collection".into());
    }
    let container = short.get_container_id().map_err(|e| e.to_string())?;
    if (
        container.data1,
        container.data2,
        container.data3,
        container.data4,
    ) == (0, 0, 0, [0; 8])
    {
        return Err("The microphone has no usable Windows container ID".into());
    }
    for candidate in api.device_list().filter(|i| {
        i.vendor_id() == info.vendor_id()
            && i.product_id() == info.product_id()
            && i.usage_page() == info.usage_page()
            && i.usage() == 0x0702
            && i.interface_number() == info.interface_number()
    }) {
        let Ok(long) = candidate.open_device(api) else {
            continue;
        };
        let Ok(other) = long.get_container_id() else {
            continue;
        };
        if (
            container.data1,
            container.data2,
            container.data3,
            container.data4,
        ) == (other.data1, other.data2, other.data3, other.data4)
        {
            return Ok(long);
        }
    }
    Err("The microphone's matching long-report collection is unavailable".into())
}
