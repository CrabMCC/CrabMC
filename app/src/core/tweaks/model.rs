use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Prioridade de agendamento de CPU do processo Java do Minecraft no Windows.
/// Nunca expõe Realtime para evitar instabilidade do sistema.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowsProcessPriority {
    BelowNormal,
    #[default]
    Normal,
    AboveNormal,
    High,
}

impl WindowsProcessPriority {
    pub fn id(self) -> &'static str {
        match self {
            Self::BelowNormal => "below_normal",
            Self::Normal => "normal",
            Self::AboveNormal => "above_normal",
            Self::High => "high",
        }
    }

    pub fn from_id(id: &str) -> Self {
        match id.trim().to_ascii_lowercase().as_str() {
            "below_normal" => Self::BelowNormal,
            "above_normal" => Self::AboveNormal,
            "high" => Self::High,
            _ => Self::Normal,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::BelowNormal => "Below Normal",
            Self::Normal => "Normal",
            Self::AboveNormal => "Above Normal",
            Self::High => "High",
        }
    }
}

/// Preferências de integração de desempenho (Linux & Windows Performance Tweaks).
/// Todas são opcionais e desabilitadas por padrão.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PerformanceTweaks {
    #[serde(default)]
    pub enable_gamemode: bool,
    #[serde(default)]
    pub enable_mangohud: bool,
    #[serde(default)]
    pub use_discrete_gpu: bool,
    #[serde(default)]
    pub use_zink: bool,
    #[serde(default)]
    pub windows_high_performance_mode: bool,
    #[serde(default)]
    pub windows_process_priority: WindowsProcessPriority,
    #[serde(default)]
    pub legacy_online_fixes: bool,
    #[serde(default)]
    pub local_skins: bool,
    #[serde(default)]
    pub use_system_glfw: bool,
    #[serde(default)]
    pub system_glfw_path: Option<String>,
    #[serde(default)]
    pub use_system_openal: bool,
    #[serde(default)]
    pub system_openal_path: Option<String>,
    #[serde(default)]
    pub use_system_sdl: bool,
    #[serde(default)]
    pub system_sdl_path: Option<String>,
}

impl PerformanceTweaks {
    pub fn any_enabled(&self) -> bool {
        self.enable_gamemode
            || self.enable_mangohud
            || self.use_discrete_gpu
            || self.use_zink
            || self.windows_high_performance_mode
            || self.windows_process_priority != WindowsProcessPriority::Normal
            || self.legacy_online_fixes
            || self.local_skins
            || self.use_system_glfw
            || self.use_system_openal
            || self.use_system_sdl
    }
}

/// Estado real de disponibilidade de uma ferramenta externa no sistema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolAvailability {
    Available,
    NotInstalled,
    Unavailable(String),
}

impl ToolAvailability {
    pub fn is_available(&self) -> bool {
        matches!(self, Self::Available)
    }

    pub fn status_label(&self, enabled: bool) -> String {
        match self {
            Self::Available => {
                if enabled {
                    "Enabled".to_string()
                } else {
                    "Available".to_string()
                }
            }
            Self::NotInstalled => "Not Installed".to_string(),
            Self::Unavailable(reason) => format!("Unavailable ({reason})"),
        }
    }

    pub fn short_label(&self) -> String {
        match self {
            Self::Available => "Available".to_string(),
            Self::NotInstalled => "Not Installed".to_string(),
            Self::Unavailable(reason) => format!("Unavailable: {reason}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuVendor {
    Nvidia,
    Amd,
    Intel,
    Other,
}

impl GpuVendor {
    pub fn label(self) -> &'static str {
        match self {
            Self::Nvidia => "NVIDIA",
            Self::Amd => "AMD",
            Self::Intel => "Intel",
            Self::Other => "Unknown",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GpuDevice {
    pub name: String,
    pub vendor: GpuVendor,
    pub pci_slot: String,
    pub is_boot_vga: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuOffloadMethod {
    Switcherooctl,
    NvidiaPrime,
    MesaDriPrime,
    WindowsDirectXPreference,
    None,
}

impl GpuOffloadMethod {
    pub fn label(self) -> &'static str {
        match self {
            Self::Switcherooctl => "switcherooctl",
            Self::NvidiaPrime => "NVIDIA PRIME Render Offload",
            Self::MesaDriPrime => "Mesa DRI_PRIME=1",
            Self::WindowsDirectXPreference => "Windows Graphics Preference (High Performance)",
            Self::None => "Unavailable",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GpuDetectionReport {
    pub integrated_gpu: Option<GpuDevice>,
    pub discrete_gpu: Option<GpuDevice>,
    pub all_gpus: Vec<GpuDevice>,
    pub offload_method: GpuOffloadMethod,
    pub switcherooctl_available: bool,
    pub detail: String,
}

impl GpuDetectionReport {
    pub fn has_discrete_gpu(&self) -> bool {
        self.discrete_gpu.is_some() && self.offload_method != GpuOffloadMethod::None
    }

    pub fn primary_adapter_label(&self) -> String {
        if self.all_gpus.is_empty() {
            "Unknown".to_string()
        } else {
            self.all_gpus
                .iter()
                .map(|g| g.name.as_str())
                .collect::<Vec<_>>()
                .join(" / ")
        }
    }
}

/// Capacidades detectadas no sistema atual (armazenadas em cache no AppState).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemCapabilities {
    pub os_name: String,
    pub cpu_arch: String,
    pub display_session: String,
    pub gamemode: ToolAvailability,
    pub gamemode_executable: Option<PathBuf>,
    pub mangohud: ToolAvailability,
    pub mangohud_executable: Option<PathBuf>,
    pub mangohud_config_path: Option<PathBuf>,
    pub vulkan_available: bool,
    pub vulkan_detail: String,
    pub zink: ToolAvailability,
    pub gpu: GpuDetectionReport,
}

impl SystemCapabilities {
    /// Estado inicial leve (sem subprocessos ou I/O) usado até a detecção em segundo plano concluir.
    pub fn placeholder() -> Self {
        Self {
            os_name: format!("{} ({})", std::env::consts::OS, std::env::consts::ARCH),
            cpu_arch: std::env::consts::ARCH.to_string(),
            display_session: if cfg!(target_os = "windows") {
                "Win32".to_string()
            } else {
                "Detecting...".to_string()
            },
            gamemode: ToolAvailability::Unavailable("Detecting...".to_string()),
            gamemode_executable: None,
            mangohud: ToolAvailability::Unavailable("Detecting...".to_string()),
            mangohud_executable: None,
            mangohud_config_path: None,
            vulkan_available: false,
            vulkan_detail: "Detecting...".to_string(),
            zink: ToolAvailability::Unavailable("Detecting...".to_string()),
            gpu: GpuDetectionReport {
                integrated_gpu: None,
                discrete_gpu: None,
                all_gpus: Vec::new(),
                offload_method: GpuOffloadMethod::None,
                switcherooctl_available: false,
                detail: "Detecting graphics adapters...".to_string(),
            },
        }
    }
}

/// Wrapper externo a ser encadeado antes do executável Java (sem shell).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandWrapper {
    pub program: String,
    pub args: Vec<String>,
}

/// Resultado resolvido da aplicação dos tweaks de desempenho para um lançamento específico.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ResolvedTweaks {
    pub wrappers: Vec<CommandWrapper>,
    pub env_vars: BTreeMap<String, String>,
    pub applied_descriptions: Vec<String>,
    pub warnings: Vec<String>,
    pub windows_high_performance_mode: bool,
    pub windows_process_priority: WindowsProcessPriority,
    pub windows_use_discrete_gpu: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_performance_defaults_and_id_roundtrip() {
        let tweaks = PerformanceTweaks::default();
        assert!(!tweaks.windows_high_performance_mode);
        assert_eq!(
            tweaks.windows_process_priority,
            WindowsProcessPriority::Normal
        );
        assert!(!tweaks.use_discrete_gpu);
        assert!(!tweaks.any_enabled());

        for priority in [
            WindowsProcessPriority::BelowNormal,
            WindowsProcessPriority::Normal,
            WindowsProcessPriority::AboveNormal,
            WindowsProcessPriority::High,
        ] {
            assert_eq!(WindowsProcessPriority::from_id(priority.id()), priority);
        }
        assert_eq!(
            WindowsProcessPriority::from_id("realtime"),
            WindowsProcessPriority::Normal
        );
        assert_eq!(
            WindowsProcessPriority::from_id("unknown"),
            WindowsProcessPriority::Normal
        );
    }

    #[test]
    fn performance_tweaks_deserializes_legacy_json_with_safe_defaults() {
        let legacy_json = r#"{"enable_gamemode":false,"use_discrete_gpu":true}"#;
        let parsed: PerformanceTweaks = serde_json::from_str(legacy_json).expect("legacy json");
        assert!(!parsed.windows_high_performance_mode);
        assert_eq!(
            parsed.windows_process_priority,
            WindowsProcessPriority::Normal
        );
        assert!(parsed.use_discrete_gpu);
        assert!(parsed.any_enabled());

        let mut high_qos_only = PerformanceTweaks::default();
        high_qos_only.windows_high_performance_mode = true;
        assert!(high_qos_only.any_enabled());

        let mut priority_only = PerformanceTweaks::default();
        priority_only.windows_process_priority = WindowsProcessPriority::High;
        assert!(priority_only.any_enabled());
    }
}
