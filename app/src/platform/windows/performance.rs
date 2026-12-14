use crate::core::tweaks::model::{
    GpuDetectionReport, GpuDevice, GpuOffloadMethod, GpuVendor, WindowsProcessPriority,
};
use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, HANDLE};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegCreateKeyExW,
    RegQueryValueExW, RegSetValueExW,
};
use windows::Win32::System::Threading::{
    ABOVE_NORMAL_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, HIGH_PRIORITY_CLASS,
    NORMAL_PRIORITY_CLASS, SetPriorityClass,
};
use windows::core::{PCWSTR, s, w};

const PROCESS_POWER_THROTTLING_INFO_CLASS: u32 = 4;
const PROCESS_POWER_THROTTLING_CURRENT_VERSION: u32 = 1;
const PROCESS_POWER_THROTTLING_EXECUTION_SPEED: u32 = 0x1;

#[repr(C)]
struct ProcessPowerThrottlingState {
    version: u32,
    control_mask: u32,
    state_mask: u32,
}

type SetProcessInformationFn = unsafe extern "system" fn(HANDLE, u32, *const c_void, u32) -> i32;

/// Detects hardware GPUs on Windows via DXGI (`CreateDXGIFactory1`) without spawning subprocesses.
/// Identifies hybrid graphics systems (2+ hardware GPUs) for NVIDIA, AMD, and Intel adapters.
pub fn detect_windows_gpus() -> GpuDetectionReport {
    let factory: IDXGIFactory1 = match unsafe { CreateDXGIFactory1() } {
        Ok(f) => f,
        Err(err) => {
            return GpuDetectionReport {
                integrated_gpu: None,
                discrete_gpu: None,
                all_gpus: Vec::new(),
                offload_method: GpuOffloadMethod::None,
                switcherooctl_available: false,
                detail: format!("Could not enumerate Windows graphics adapters: {err}"),
            };
        }
    };

    let mut adapters: Vec<(GpuDevice, usize)> = Vec::new();
    let mut index = 0u32;
    while let Ok(adapter) = unsafe { factory.EnumAdapters1(index) } {
        index += 1;
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
            continue;
        };
        if (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0 {
            continue;
        }
        let end = desc
            .Description
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(desc.Description.len());
        let name = String::from_utf16_lossy(&desc.Description[..end])
            .trim()
            .to_string();
        if name.is_empty() {
            continue;
        }
        let vendor = match desc.VendorId {
            0x10DE => GpuVendor::Nvidia,
            0x1002 | 0x1022 => GpuVendor::Amd,
            0x8086 => GpuVendor::Intel,
            _ => GpuVendor::Other,
        };
        let device = GpuDevice {
            name,
            vendor,
            pci_slot: format!("DXGI:{:04X}:{:04X}", desc.VendorId, desc.DeviceId),
            is_boot_vga: adapters.is_empty(),
        };
        let vram = desc.DedicatedVideoMemory;
        if !adapters
            .iter()
            .any(|(existing, _)| existing.name == device.name)
        {
            adapters.push((device, vram));
        }
    }

    let all_gpus: Vec<GpuDevice> = adapters.iter().map(|(d, _)| d.clone()).collect();
    if adapters.len() < 2 {
        let detail = if let Some(single) = all_gpus.first() {
            format!(
                "Single graphics adapter detected ({}). No alternative discrete GPU available.",
                single.name
            )
        } else {
            "No hardware graphics adapters detected.".to_string()
        };
        return GpuDetectionReport {
            integrated_gpu: all_gpus.first().cloned(),
            discrete_gpu: None,
            all_gpus,
            offload_method: GpuOffloadMethod::None,
            switcherooctl_available: false,
            detail,
        };
    }

    // Hybrid graphics: select highest dedicated VRAM adapter as discrete GPU and lowest as integrated.
    adapters.sort_by_key(|(_, vram)| *vram);
    let integrated = adapters.first().map(|(d, _)| d.clone());
    let discrete = adapters.last().map(|(d, _)| d.clone());
    let detail = match (&integrated, &discrete) {
        (Some(i), Some(d)) => format!(
            "Hybrid graphics detected: {} (iGPU) + {} (dGPU). Final GPU selection is controlled by Windows and the graphics driver.",
            i.name, d.name
        ),
        (_, Some(d)) => format!("High-performance GPU detected: {}.", d.name),
        _ => "Multiple graphics adapters detected.".to_string(),
    };

    GpuDetectionReport {
        integrated_gpu: integrated,
        discrete_gpu: discrete,
        all_gpus,
        offload_method: GpuOffloadMethod::WindowsDirectXPreference,
        switcherooctl_available: false,
        detail,
    }
}

/// Requests Windows High-Performance GPU (`GpuPreference=2;`) for `java_exe` via the standard
/// per-user DirectX Graphics Settings registry key (`HKCU\Software\Microsoft\DirectX\UserGpuPreferences`)
/// without requiring administrator privileges and without overwriting any existing user preference.
pub fn ensure_windows_gpu_preference(java_exe: &Path) -> (Option<String>, Option<String>) {
    let exe_str = java_exe.to_string_lossy();
    let value_name: Vec<u16> = java_exe
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    let mut hkey = HKEY::default();
    let open_res = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\DirectX\\UserGpuPreferences"),
            0,
            PCWSTR::null(),
            windows::Win32::System::Registry::REG_OPTION_NON_VOLATILE,
            KEY_QUERY_VALUE | KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
    };
    if open_res != ERROR_SUCCESS {
        return (
            None,
            Some(format!(
                "Could not open Windows Graphics Preferences key for '{exe_str}' (error {}).",
                open_res.0
            )),
        );
    }

    // Preserve any existing user-defined graphics preference for this Java executable.
    let mut existing_len = 0u32;
    let query_res = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(value_name.as_ptr()),
            None,
            None,
            None,
            Some(&mut existing_len),
        )
    };
    if query_res == ERROR_SUCCESS && existing_len > 0 {
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        return (
            Some(format!(
                "Windows GPU preference already configured by user for '{exe_str}'; preserving existing setting."
            )),
            None,
        );
    }
    if query_res != ERROR_FILE_NOT_FOUND && query_res != ERROR_SUCCESS {
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        return (
            None,
            Some(format!(
                "Could not query Windows GPU preference for '{exe_str}' (error {}).",
                query_res.0
            )),
        );
    }

    let pref_data: Vec<u16> = "GpuPreference=2;"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let byte_slice =
        unsafe { std::slice::from_raw_parts(pref_data.as_ptr().cast::<u8>(), pref_data.len() * 2) };
    let set_res = unsafe {
        RegSetValueExW(
            hkey,
            PCWSTR(value_name.as_ptr()),
            0,
            REG_SZ,
            Some(byte_slice),
        )
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }

    if set_res == ERROR_SUCCESS {
        (
            Some(format!(
                "Requested Windows High-Performance GPU preference for '{exe_str}' (subject to Windows/driver policy)."
            )),
            None,
        )
    } else {
        (
            None,
            Some(format!(
                "Failed to set Windows High-Performance GPU preference for '{exe_str}' (error {}).",
                set_res.0
            )),
        )
    }
}

/// Applies Windows HighQoS (`SetProcessInformation(ProcessPowerThrottling)`) and
/// process priority (`SetPriorityClass`) directly to the spawned Minecraft Java child handle.
/// Never touches CrabMC's own process or system-wide power plans.
pub fn apply_windows_process_tweaks(
    raw_handle: *mut c_void,
    high_qos: bool,
    priority: WindowsProcessPriority,
) -> (Vec<String>, Vec<String>) {
    let mut applied = Vec::new();
    let mut warnings = Vec::new();
    if raw_handle.is_null() {
        return (applied, warnings);
    }
    let handle = HANDLE(raw_handle);

    if high_qos {
        match apply_high_qos(handle) {
            Ok(()) => applied.push(
                "Windows High Performance Mode (HighQoS / PowerThrottling disabled)".to_string(),
            ),
            Err(reason) => warnings.push(format!(
                "Windows High Performance Mode not applied: {reason}"
            )),
        }
    }

    if priority != WindowsProcessPriority::Normal {
        let class = match priority {
            WindowsProcessPriority::BelowNormal => BELOW_NORMAL_PRIORITY_CLASS,
            WindowsProcessPriority::Normal => NORMAL_PRIORITY_CLASS,
            WindowsProcessPriority::AboveNormal => ABOVE_NORMAL_PRIORITY_CLASS,
            WindowsProcessPriority::High => HIGH_PRIORITY_CLASS,
        };
        match unsafe { SetPriorityClass(handle, class) } {
            Ok(()) => applied.push(format!("Windows Process Priority ({})", priority.label())),
            Err(err) => warnings.push(format!(
                "Failed to apply Windows Process Priority ({}): {err}",
                priority.label()
            )),
        }
    }

    (applied, warnings)
}

fn apply_high_qos(handle: HANDLE) -> std::result::Result<(), String> {
    let module = unsafe { GetModuleHandleW(w!("kernel32.dll")) }
        .map_err(|e| format!("kernel32.dll unavailable: {e}"))?;
    let proc_addr =
        unsafe { GetProcAddress(module, s!("SetProcessInformation")) }.ok_or_else(|| {
            "SetProcessInformation is not supported on this Windows version".to_string()
        })?;
    let set_proc_info: SetProcessInformationFn = unsafe { std::mem::transmute(proc_addr) };
    let state = ProcessPowerThrottlingState {
        version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        control_mask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        state_mask: 0, // Explicitly disable execution speed throttling (HighQoS)
    };
    let ok = unsafe {
        set_proc_info(
            handle,
            PROCESS_POWER_THROTTLING_INFO_CLASS,
            (&state as *const ProcessPowerThrottlingState).cast::<c_void>(),
            std::mem::size_of::<ProcessPowerThrottlingState>() as u32,
        )
    };
    if ok != 0 {
        Ok(())
    } else {
        Err(format!(
            "ProcessPowerThrottling rejected by OS ({})",
            std::io::Error::last_os_error()
        ))
    }
}
