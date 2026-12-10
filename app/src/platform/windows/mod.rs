use crate::core::tweaks::model::{
    GpuDetectionReport, GpuOffloadMethod, SystemCapabilities, ToolAvailability,
};
use crate::error::Result;
use std::path::PathBuf;

#[repr(C)]
struct MemoryStatusEx {
    dw_length: u32,
    dw_memory_load: u32,
    ull_total_phys: u64,
    ull_avail_phys: u64,
    ull_total_page_file: u64,
    ull_avail_page_file: u64,
    ull_total_virtual: u64,
    ull_avail_virtual: u64,
    ull_avail_extended_virtual: u64,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalMemoryStatusEx(lp_buffer: *mut MemoryStatusEx) -> i32;
}

/// Consulta a memória física total e disponível do Windows em MiB via `GlobalMemoryStatusEx`.
pub fn detect_windows_memory_mib() -> Option<(u64, u64)> {
    let mut status = MemoryStatusEx {
        dw_length: std::mem::size_of::<MemoryStatusEx>() as u32,
        dw_memory_load: 0,
        ull_total_phys: 0,
        ull_avail_phys: 0,
        ull_total_page_file: 0,
        ull_avail_page_file: 0,
        ull_total_virtual: 0,
        ull_avail_virtual: 0,
        ull_avail_extended_virtual: 0,
    };
    let ok = unsafe { GlobalMemoryStatusEx(&mut status) };
    if ok != 0 && status.ull_total_phys > 0 {
        Some((
            status.ull_total_phys / (1024 * 1024),
            status.ull_avail_phys / (1024 * 1024),
        ))
    } else {
        None
    }
}

/// No Windows as ferramentas específicas de Linux não estão disponíveis.
pub fn detect_windows_capabilities() -> SystemCapabilities {
    SystemCapabilities {
        os_name: format!("Windows ({})", std::env::consts::ARCH),
        cpu_arch: std::env::consts::ARCH.to_string(),
        display_session: "Win32".to_string(),
        gamemode: ToolAvailability::Unavailable("Linux only".to_string()),
        gamemode_executable: None,
        mangohud: ToolAvailability::Unavailable("Linux only".to_string()),
        mangohud_executable: None,
        mangohud_config_path: None,
        vulkan_available: false,
        vulkan_detail: "Not probed on Windows".to_string(),
        zink: ToolAvailability::Unavailable("Linux only".to_string()),
        gpu: GpuDetectionReport {
            integrated_gpu: None,
            discrete_gpu: None,
            all_gpus: Vec::new(),
            offload_method: GpuOffloadMethod::None,
            switcherooctl_available: false,
            detail: "GPU offload selection is managed by Windows graphics settings.".to_string(),
        },
    }
}

pub fn pick_folder_native(title: &str) -> Result<Option<PathBuf>> {
    Ok(rfd::FileDialog::new().set_title(title).pick_folder())
}

pub fn pick_open_file_native(
    title: &str,
    filter_label: &str,
    extensions: &[&str],
) -> Result<Option<PathBuf>> {
    let mut dialog = rfd::FileDialog::new().set_title(title);
    if !extensions.is_empty() {
        dialog = dialog.add_filter(filter_label, extensions);
    }
    Ok(dialog.pick_file())
}

pub fn pick_save_file_native(
    title: &str,
    filter_label: &str,
    extensions: &[&str],
    default_name: Option<&str>,
) -> Result<Option<PathBuf>> {
    let mut dialog = rfd::FileDialog::new().set_title(title);
    if !extensions.is_empty() {
        dialog = dialog.add_filter(filter_label, extensions);
    }
    if let Some(name) = default_name {
        dialog = dialog.set_file_name(name);
    }
    Ok(dialog.save_file())
}

pub fn pick_java_executable_native() -> Result<Option<PathBuf>> {
    let mut dialog = rfd::FileDialog::new()
        .set_title("Select Java Executable")
        .add_filter("Java Executable", &["exe"]);
    if let Ok(pf) = std::env::var("ProgramFiles") {
        let java_dir = PathBuf::from(&pf).join("Java");
        if java_dir.is_dir() {
            dialog = dialog.set_directory(java_dir);
        }
    }
    Ok(dialog.pick_file())
}

pub fn pick_icon_file_native() -> Result<Option<PathBuf>> {
    pick_open_file_native(
        "Import Instance Icon",
        "Images (PNG, JPEG, WebP)",
        &["png", "jpg", "jpeg", "webp"],
    )
}

pub fn pick_modpack_file_native() -> Result<Option<PathBuf>> {
    pick_open_file_native(
        "Import Modpack",
        "Modpacks (ZIP, MRPACK)",
        &["zip", "mrpack"],
    )
}
