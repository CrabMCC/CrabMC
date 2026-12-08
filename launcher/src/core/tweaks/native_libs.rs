use std::path::{Path, PathBuf};

use crate::core::minecraft::metadata::VersionMetadata;
use crate::core::tweaks::model::PerformanceTweaks;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeLibKind {
    Glfw,
    OpenAl,
    Sdl,
}

impl NativeLibKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Glfw => "GLFW",
            Self::OpenAl => "OpenAL",
            Self::Sdl => "SDL",
        }
    }

    pub fn jvm_property(self) -> &'static str {
        match self {
            Self::Glfw => "org.lwjgl.glfw.libname",
            Self::OpenAl => "org.lwjgl.openal.libname",
            Self::Sdl => "org.lwjgl.sdl.libname",
        }
    }

    #[cfg(target_os = "linux")]
    fn candidate_filenames(self) -> &'static [&'static str] {
        match self {
            Self::Glfw => &["libglfw.so.3", "libglfw.so"],
            Self::OpenAl => &["libopenal.so.1", "libopenal.so"],
            Self::Sdl => &[
                "libSDL3.so.0",
                "libSDL3.so",
                "libSDL2-2.0.so.0",
                "libSDL2.so",
            ],
        }
    }

    #[cfg(target_os = "windows")]
    fn candidate_filenames(self) -> &'static [&'static str] {
        match self {
            Self::Glfw => &["glfw3.dll", "glfw.dll"],
            Self::OpenAl => &["OpenAL32.dll", "soft_oal.dll"],
            Self::Sdl => &["SDL3.dll", "SDL2.dll"],
        }
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    fn candidate_filenames(self) -> &'static [&'static str] {
        &[]
    }
}

/// Auto-detects a host-compatible system shared library for GLFW, OpenAL, or SDL.
pub fn auto_detect_native_lib(kind: NativeLibKind) -> Option<PathBuf> {
    let mut search_dirs: Vec<PathBuf> = Vec::new();
    #[cfg(target_os = "linux")]
    {
        #[cfg(target_arch = "x86_64")]
        search_dirs.extend([
            PathBuf::from("/usr/lib/x86_64-linux-gnu"),
            PathBuf::from("/usr/lib64"),
            PathBuf::from("/usr/lib"),
            PathBuf::from("/usr/local/lib"),
            PathBuf::from("/lib/x86_64-linux-gnu"),
        ]);
        #[cfg(target_arch = "aarch64")]
        search_dirs.extend([
            PathBuf::from("/usr/lib/aarch64-linux-gnu"),
            PathBuf::from("/usr/lib64"),
            PathBuf::from("/usr/lib"),
            PathBuf::from("/usr/local/lib"),
            PathBuf::from("/lib/aarch64-linux-gnu"),
        ]);
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(sysroot) = std::env::var_os("SystemRoot").map(PathBuf::from) {
            search_dirs.push(sysroot.join("System32"));
        }
        if let Some(path_env) = std::env::var_os("PATH") {
            search_dirs.extend(std::env::split_paths(&path_env));
        }
    }

    for dir in search_dirs {
        for name in kind.candidate_filenames() {
            let candidate = dir.join(name);
            if validate_native_library(&candidate).is_ok() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Validates that a library path exists, is a regular file, and matches the host binary architecture.
pub fn validate_native_library(path: &Path) -> Result<PathBuf, String> {
    if !path.is_file() {
        return Err(format!("Library file not found: {}", path.display()));
    }
    let header = read_header_bytes(path)
        .map_err(|e| format!("Could not read library '{}': {e}", path.display()))?;
    validate_binary_arch_header(&header, path)?;
    Ok(path.to_path_buf())
}

fn read_header_bytes(path: &Path) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let mut buf = vec![0u8; 512];
    let n = f.read(&mut buf)?;
    buf.truncate(n);
    Ok(buf)
}

#[cfg(target_os = "linux")]
fn validate_binary_arch_header(header: &[u8], path: &Path) -> Result<(), String> {
    if header.len() < 20 || &header[0..4] != b"\x7fELF" {
        return Err(format!(
            "'{}' is not a valid ELF shared library.",
            path.display()
        ));
    }
    let elf_class = header[4]; // 2 = 64-bit
    let e_machine = u16::from_le_bytes([header[18], header[19]]);
    #[cfg(target_arch = "x86_64")]
    let expected_machine = 0x3Eu16; // EM_X86_64
    #[cfg(target_arch = "aarch64")]
    let expected_machine = 0xB7u16; // EM_AARCH64
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    let expected_machine = e_machine;

    if elf_class != 2 || e_machine != expected_machine {
        return Err(format!(
            "Architecture mismatch for '{}' (expected 64-bit host ELF).",
            path.display()
        ));
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn validate_binary_arch_header(header: &[u8], path: &Path) -> Result<(), String> {
    if header.len() < 64 || &header[0..2] != b"MZ" {
        return Err(format!("'{}' is not a valid Windows DLL.", path.display()));
    }
    let pe_offset = u32::from_le_bytes([header[60], header[61], header[62], header[63]]) as usize;
    if pe_offset + 6 > header.len() || &header[pe_offset..pe_offset + 4] != b"PE\0\0" {
        return Err(format!(
            "'{}' does not contain a valid PE header.",
            path.display()
        ));
    }
    let machine = u16::from_le_bytes([header[pe_offset + 4], header[pe_offset + 5]]);
    #[cfg(target_arch = "x86_64")]
    let expected_machine = 0x8664u16; // IMAGE_FILE_MACHINE_AMD64
    #[cfg(target_arch = "aarch64")]
    let expected_machine = 0xAA64u16; // IMAGE_FILE_MACHINE_ARM64
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    let expected_machine = machine;

    if machine != expected_machine {
        return Err(format!(
            "Architecture mismatch for '{}' (expected 64-bit host DLL).",
            path.display()
        ));
    }
    Ok(())
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn validate_binary_arch_header(_header: &[u8], _path: &Path) -> Result<(), String> {
    Ok(())
}

/// Checks whether a Minecraft version string supports LWJGL 3 (Minecraft 1.13+).
pub fn is_lwjgl3_minecraft_version(mc_version: &str) -> bool {
    let clean = mc_version.trim();
    let mut parts = clean.split('.');
    let major = parts.next().and_then(|s| s.parse::<u32>().ok());
    let minor = parts.next().and_then(|s| {
        let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
        digits.parse::<u32>().ok()
    });
    match (major, minor) {
        (Some(maj), Some(min)) => maj > 1 || (maj == 1 && min >= 13),
        (Some(maj), None) => maj >= 2,
        _ => false,
    }
}

/// Checks whether a Minecraft version metadata uses LWJGL 3 and/or LWJGL SDL.
pub fn detect_version_native_lib_support(version: &VersionMetadata) -> (bool, bool) {
    let has_lwjgl3 = version.libraries.iter().any(|l| {
        l.name.starts_with("org.lwjgl:lwjgl:")
            || l.name.starts_with("org.lwjgl:lwjgl-glfw:")
            || l.name.starts_with("org.lwjgl:lwjgl-openal:")
    });
    let has_sdl = version
        .libraries
        .iter()
        .any(|l| l.name.starts_with("org.lwjgl:lwjgl-sdl:"));
    (has_lwjgl3, has_sdl)
}

/// Resolves validated `-Dorg.lwjgl.*.libname=<path>` JVM arguments for enabled system native libraries.
/// Any invalid or incompatible override safely falls back to Minecraft's bundled library with a warning.
pub fn resolve_native_library_jvm_args(
    tweaks: &PerformanceTweaks,
    version: &VersionMetadata,
) -> (Vec<String>, Vec<String>) {
    let mut jvm_args = Vec::new();
    let mut warnings = Vec::new();
    let (has_lwjgl3, has_sdl) = detect_version_native_lib_support(version);

    let checks = [
        (
            NativeLibKind::Glfw,
            tweaks.use_system_glfw,
            tweaks.system_glfw_path.as_deref(),
            has_lwjgl3,
        ),
        (
            NativeLibKind::OpenAl,
            tweaks.use_system_openal,
            tweaks.system_openal_path.as_deref(),
            has_lwjgl3,
        ),
        (
            NativeLibKind::Sdl,
            tweaks.use_system_sdl,
            tweaks.system_sdl_path.as_deref(),
            has_lwjgl3 && has_sdl,
        ),
    ];

    for (kind, enabled, custom_path, supported) in checks {
        if !enabled {
            continue;
        }
        if !supported {
            warnings.push(format!(
                "System {} override is not supported by Minecraft {} (using bundled library).",
                kind.label(),
                version.id
            ));
            continue;
        }

        let resolved_path = custom_path
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .or_else(|| auto_detect_native_lib(kind));

        match resolved_path {
            Some(path) => match validate_native_library(&path) {
                Ok(valid) => {
                    jvm_args.push(format!("-D{}={}", kind.jvm_property(), valid.display()));
                }
                Err(reason) => {
                    warnings.push(format!(
                        "Invalid system {} library ({reason}); falling back to bundled library.",
                        kind.label()
                    ));
                }
            },
            None => {
                warnings.push(format!(
                    "System {} override enabled, but no compatible system library was found; falling back to bundled library.",
                    kind.label()
                ));
            }
        }
    }

    (jvm_args, warnings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lwjgl3_version_detection_distinguishes_legacy_and_modern() {
        assert!(!is_lwjgl3_minecraft_version("1.12.2"));
        assert!(!is_lwjgl3_minecraft_version("1.8.9"));
        assert!(is_lwjgl3_minecraft_version("1.13"));
        assert!(is_lwjgl3_minecraft_version("1.21.4"));
    }

    #[test]
    fn invalid_library_path_is_rejected() {
        let res = validate_native_library(Path::new("/nonexistent/libglfw.so.3"));
        assert!(res.is_err());
    }
}
