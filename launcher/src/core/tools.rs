use crate::core::config::ToolsSettings;
use crate::error::{LauncherError, Result};
use std::path::{Path, PathBuf};
use std::process::Command;

pub const JPROFILER_URL: &str = "https://www.ej-technologies.com/products/jprofiler/overview.html";
pub const VISUALVM_URL: &str = "https://visualvm.github.io/";
pub const MCEDIT_URL: &str = "https://www.mcedit.net/";
pub const DEFAULT_JPROFILER_PORT: u16 = 8849;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfilerKind {
    JProfiler,
    VisualVm,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCheckResult {
    pub valid: bool,
    pub message: String,
    pub resolved_path: Option<PathBuf>,
}

impl ToolCheckResult {
    fn ok(message: impl Into<String>, resolved_path: PathBuf) -> Self {
        Self {
            valid: true,
            message: message.into(),
            resolved_path: Some(resolved_path),
        }
    }

    fn err(message: impl Into<String>) -> Self {
        Self {
            valid: false,
            message: message.into(),
            resolved_path: None,
        }
    }
}

/// Checks if a file exists and, on Unix, has executable permission (or is a shared library when `allow_non_exec`).
fn is_valid_executable(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path)
            .map(|m| m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Resolves the JProfiler native JVMTI agent library (`libjprofilerti.so` / `jprofilerti.dll`)
/// from either the JProfiler installation root, its `bin/` executable, or the agent library itself.
pub fn resolve_jprofiler_agent(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path = PathBuf::from(trimmed);
    if !path.exists() {
        return None;
    }

    // Direct pointer to the agent library file
    if path.is_file() {
        let fname = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if fname.contains("jprofilerti")
            && (fname.ends_with(".so") || fname.ends_with(".dll") || fname.ends_with(".jnilib"))
        {
            return Some(path);
        }
    }

    // Determine candidate installation root directory
    let root_dir = if path.is_dir() {
        path
    } else {
        // User pointed to `<root>/bin/jprofiler(.exe)` -> walk up to `<root>`
        let parent = path.parent()?;
        if parent
            .file_name()
            .and_then(|s| s.to_str())
            .map(|s| s.eq_ignore_ascii_case("bin"))
            .unwrap_or(false)
        {
            parent.parent()?.to_path_buf()
        } else {
            parent.to_path_buf()
        }
    };

    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    let candidates = [
        "bin/linux-x64/libjprofilerti.so",
        "bin/linux-x86/libjprofilerti.so",
    ];
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    let candidates = [
        "bin/linux-aarch64/libjprofilerti.so",
        "bin/linux-arm64/libjprofilerti.so",
        "bin/linux-x64/libjprofilerti.so",
    ];
    #[cfg(all(
        target_os = "linux",
        not(any(target_arch = "x86_64", target_arch = "aarch64"))
    ))]
    let candidates = ["bin/linux-x64/libjprofilerti.so"];
    #[cfg(target_os = "windows")]
    let candidates = [
        "bin/windows-x64/jprofilerti.dll",
        "bin/windows/jprofilerti.dll",
    ];
    #[cfg(target_os = "macos")]
    let candidates = [
        "bin/macos/libjprofilerti.jnilib",
        "bin/macos/libjprofilerti.dylib",
    ];

    for rel in candidates {
        let candidate = root_dir.join(rel);
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    None
}

/// Resolves the JProfiler GUI executable if present alongside the configured path.
pub fn resolve_jprofiler_gui(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path = PathBuf::from(trimmed);
    if path.is_file() && is_valid_executable(&path) {
        let fname = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if fname.starts_with("jprofiler") && !fname.contains("jprofilerti") {
            return Some(path);
        }
    }
    let root_dir = if path.is_dir() {
        path
    } else {
        path.parent()?.parent().map(Path::to_path_buf)?
    };
    #[cfg(target_os = "windows")]
    let candidates = ["bin/jprofiler.exe"];
    #[cfg(not(target_os = "windows"))]
    let candidates = ["bin/jprofiler"];
    for rel in candidates {
        let c = root_dir.join(rel);
        if is_valid_executable(&c) {
            return Some(c);
        }
    }
    None
}

pub fn check_jprofiler(raw: &str) -> ToolCheckResult {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return ToolCheckResult::err("Not configured");
    }
    if let Some(agent) = resolve_jprofiler_agent(trimmed) {
        ToolCheckResult::ok(
            format!("JProfiler agent found ({})", agent.display()),
            agent,
        )
    } else if !Path::new(trimmed).exists() {
        ToolCheckResult::err("Path does not exist")
    } else {
        ToolCheckResult::err("JProfiler agent library not found in this directory")
    }
}

/// Builds the `-agentpath:...` JVM argument for JProfiler (no shell quoting needed).
pub fn jprofiler_agent_jvm_arg(raw: &str, port: u16) -> Result<String> {
    let agent = resolve_jprofiler_agent(raw).ok_or_else(|| {
        LauncherError::InvalidMetadata(
            "JProfiler is not properly configured or its agent library could not be found.".into(),
        )
    })?;
    Ok(format!("-agentpath:{}=port={port},nowait", agent.display()))
}

pub fn resolve_visualvm_executable(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path = PathBuf::from(trimmed);
    if path.is_file() {
        if is_valid_executable(&path) {
            return Some(path);
        }
        return None;
    }
    if path.is_dir() {
        #[cfg(target_os = "windows")]
        let candidates = ["bin/visualvm.exe", "bin/jvisualvm.exe", "visualvm.exe"];
        #[cfg(not(target_os = "windows"))]
        let candidates = ["bin/visualvm", "bin/jvisualvm", "visualvm", "jvisualvm"];
        for rel in candidates {
            let c = path.join(rel);
            if is_valid_executable(&c) {
                return Some(c);
            }
        }
    }
    None
}

pub fn check_visualvm(raw: &str) -> ToolCheckResult {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return ToolCheckResult::err("Not configured");
    }
    if let Some(exe) = resolve_visualvm_executable(trimmed) {
        ToolCheckResult::ok(format!("VisualVM ready ({})", exe.display()), exe)
    } else if !Path::new(trimmed).exists() {
        ToolCheckResult::err("Path does not exist")
    } else {
        ToolCheckResult::err("VisualVM executable not found or not executable")
    }
}

/// Attaches VisualVM asynchronously to a running Minecraft Java process PID.
pub fn attach_visualvm(raw: &str, pid: u32) -> Result<()> {
    let exe = resolve_visualvm_executable(raw).ok_or_else(|| {
        LauncherError::InvalidMetadata(
            "VisualVM executable was not found or is no longer accessible.".into(),
        )
    })?;
    Command::new(&exe)
        .arg("--openpid")
        .arg(pid.to_string())
        .spawn()
        .map_err(|source| LauncherError::Io { path: exe, source })?;
    Ok(())
}

pub fn resolve_mcedit_executable(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path = PathBuf::from(trimmed);
    if path.is_file() {
        if is_valid_executable(&path) {
            return Some(path);
        }
        return None;
    }
    if path.is_dir() {
        #[cfg(target_os = "windows")]
        let candidates = ["mcedit.exe", "mcedit2.exe", "MCEdit.exe"];
        #[cfg(not(target_os = "windows"))]
        let candidates = ["mcedit", "mcedit2", "mcedit.sh"];
        for rel in candidates {
            let c = path.join(rel);
            if is_valid_executable(&c) {
                return Some(c);
            }
        }
    }
    None
}

pub fn check_mcedit(raw: &str) -> ToolCheckResult {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return ToolCheckResult::err("Not configured");
    }
    if let Some(exe) = resolve_mcedit_executable(trimmed) {
        ToolCheckResult::ok(format!("MCEdit ready ({})", exe.display()), exe)
    } else if !Path::new(trimmed).exists() {
        ToolCheckResult::err("Path does not exist")
    } else {
        ToolCheckResult::err("MCEdit executable not found or not executable")
    }
}

/// Opens a Minecraft world directory (passing `level.dat` when present) in MCEdit without a shell.
pub fn launch_mcedit(raw: &str, world_dir: &Path) -> Result<()> {
    let exe = resolve_mcedit_executable(raw).ok_or_else(|| {
        LauncherError::InvalidMetadata(
            "MCEdit executable was not found or is no longer accessible.".into(),
        )
    })?;
    let level_dat = world_dir.join("level.dat");
    let target = if level_dat.is_file() {
        level_dat
    } else {
        world_dir.to_path_buf()
    };
    Command::new(&exe)
        .arg(&target)
        .spawn()
        .map_err(|source| LauncherError::Io { path: exe, source })?;
    Ok(())
}

pub fn resolve_text_editor_executable(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path = PathBuf::from(trimmed);
    if path.is_file() && is_valid_executable(&path) {
        return Some(path);
    }
    None
}

pub fn check_text_editor(raw: &str) -> ToolCheckResult {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return ToolCheckResult::err("Not configured");
    }
    if let Some(exe) = resolve_text_editor_executable(trimmed) {
        ToolCheckResult::ok(format!("Text editor ready ({})", exe.display()), exe)
    } else if !Path::new(trimmed).exists() {
        ToolCheckResult::err("Path does not exist")
    } else {
        ToolCheckResult::err("File is not executable")
    }
}

/// Opens a text/config/JSON file using the configured custom text editor, or falls back to the OS default.
pub fn open_file_in_text_editor(path: &Path, tools: &ToolsSettings) -> Result<()> {
    if !tools.use_system_text_editor {
        if let Some(ref raw) = tools.text_editor {
            if let Some(exe) = resolve_text_editor_executable(raw) {
                Command::new(&exe)
                    .arg(path)
                    .spawn()
                    .map_err(|source| LauncherError::Io { path: exe, source })?;
                return Ok(());
            }
        }
    }
    open::that(path).map_err(|source| LauncherError::OpenFolder {
        path: path.to_path_buf(),
        source,
    })
}

pub fn is_jprofiler_available(tools: &ToolsSettings) -> bool {
    tools
        .jprofiler_path
        .as_deref()
        .map(|p| resolve_jprofiler_agent(p).is_some())
        .unwrap_or(false)
}

pub fn is_visualvm_available(tools: &ToolsSettings) -> bool {
    tools
        .visualvm_path
        .as_deref()
        .map(|p| resolve_visualvm_executable(p).is_some())
        .unwrap_or(false)
}

pub fn is_mcedit_available(tools: &ToolsSettings) -> bool {
    tools
        .mcedit_path
        .as_deref()
        .map(|p| resolve_mcedit_executable(p).is_some())
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_jprofiler_agent_in_directory_with_spaces() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("JProfiler 14 Custom");
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        let agent = root.join("bin/linux-x64/libjprofilerti.so");
        #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
        let agent = root.join("bin/linux-aarch64/libjprofilerti.so");
        #[cfg(target_os = "windows")]
        let agent = root.join("bin/windows-x64/jprofilerti.dll");
        #[cfg(target_os = "macos")]
        let agent = root.join("bin/macos/libjprofilerti.jnilib");

        std::fs::create_dir_all(agent.parent().unwrap()).unwrap();
        std::fs::write(&agent, b"stub").unwrap();

        let check = check_jprofiler(&root.to_string_lossy());
        assert!(check.valid);
        assert_eq!(check.resolved_path.as_deref(), Some(agent.as_path()));

        let arg = jprofiler_agent_jvm_arg(&root.to_string_lossy(), 8849).unwrap();
        assert!(arg.starts_with("-agentpath:"));
        assert!(arg.ends_with("=port=8849,nowait"));
        assert!(arg.contains("JProfiler 14 Custom"));
    }

    #[test]
    fn validates_missing_tools_as_invalid() {
        assert!(!check_jprofiler("/nonexistent/jprofiler").valid);
        assert!(!check_visualvm("/nonexistent/visualvm").valid);
        assert!(!check_mcedit("/nonexistent/mcedit").valid);
        assert!(!check_text_editor("/nonexistent/editor").valid);
    }
}
