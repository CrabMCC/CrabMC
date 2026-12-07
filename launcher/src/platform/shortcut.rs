use std::path::{Path, PathBuf};

use crate::error::{LauncherError, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShortcutDestination {
    Desktop,
    CustomDir(PathBuf),
}

#[derive(Debug, Clone)]
pub struct ShortcutSpec {
    pub shortcut_name: String,
    pub instance_id: String,
    pub instance_name: String,
    pub destination: ShortcutDestination,
    pub account_id: Option<String>,
    pub server_address: Option<String>,
    pub icon_source_path: Option<PathBuf>,
    pub icon_cache_dir: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutCreated {
    pub path: PathBuf,
}

/// Resolves the persistent launcher executable path, honoring `$APPIMAGE` on Linux
/// and avoiding ephemeral `/tmp/.mount_*` AppImage mount paths.
pub fn resolve_launcher_executable() -> Result<PathBuf> {
    #[cfg(target_os = "linux")]
    if let Ok(appimage) = std::env::var("APPIMAGE") {
        let p = PathBuf::from(appimage.trim());
        if p.is_file() {
            return Ok(std::fs::canonicalize(&p).unwrap_or(p));
        }
    }
    let exe = std::env::current_exe().map_err(|e| {
        LauncherError::Launch(format!("Failed to resolve launcher executable path: {e}"))
    })?;
    let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
    if !exe.is_file() {
        return Err(LauncherError::Launch(format!(
            "Resolved launcher executable does not exist: {}",
            exe.display()
        )));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(&exe) {
            if meta.permissions().mode() & 0o111 == 0 {
                return Err(LauncherError::Launch(format!(
                    "Resolved launcher binary is not executable: {}",
                    exe.display()
                )));
            }
        }
    }
    Ok(exe)
}

/// Sanitizes a shortcut display name into a safe filename stem across Linux and Windows.
pub fn sanitize_shortcut_filename(name: &str) -> String {
    let cleaned: String = name
        .trim()
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim_matches(|c| c == '.' || c == ' ');
    if trimmed.is_empty() {
        "CrabMC Instance".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Resolves the user's Desktop directory on Linux (XDG user-dirs) and Windows.
pub fn resolve_desktop_dir() -> Result<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            let user_dirs = home.join(".config").join("user-dirs.dirs");
            if let Ok(content) = std::fs::read_to_string(&user_dirs) {
                for line in content.lines() {
                    let trimmed = line.trim();
                    if let Some(rest) = trimmed.strip_prefix("XDG_DESKTOP_DIR=") {
                        let unquoted = rest.trim().trim_matches('"');
                        let expanded = if let Some(rel) = unquoted.strip_prefix("$HOME/") {
                            home.join(rel)
                        } else if unquoted == "$HOME" {
                            home.clone()
                        } else {
                            PathBuf::from(unquoted)
                        };
                        if !expanded.as_os_str().is_empty() {
                            return Ok(expanded);
                        }
                    }
                }
            }
            return Ok(home.join("Desktop"));
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let Some(profile) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
            return Ok(profile.join("Desktop"));
        }
    }

    if let Some(dir) =
        directories::UserDirs::new().and_then(|u| u.desktop_dir().map(Path::to_path_buf))
    {
        return Ok(dir);
    }

    Err(LauncherError::Launch(
        "Could not determine the Desktop directory.".to_string(),
    ))
}

/// Computes the final shortcut file path (`.desktop` on Linux, `.lnk` on Windows).
pub fn resolve_shortcut_target_path(
    shortcut_name: &str,
    destination: &ShortcutDestination,
) -> Result<PathBuf> {
    let dir = match destination {
        ShortcutDestination::Desktop => resolve_desktop_dir()?,
        ShortcutDestination::CustomDir(d) => {
            if d.as_os_str().is_empty() {
                return Err(LauncherError::Launch(
                    "Please choose a valid destination folder.".to_string(),
                ));
            }
            d.clone()
        }
    };
    let stem = sanitize_shortcut_filename(shortcut_name);
    #[cfg(target_os = "windows")]
    let filename = format!("{stem}.lnk");
    #[cfg(not(target_os = "windows"))]
    let filename = format!("{stem}.desktop");

    Ok(dir.join(filename))
}

/// Builds the CLI argument vector for launching an instance directly (never includes credentials).
pub fn build_cli_launch_args(
    instance_id: &str,
    account_id: Option<&str>,
    server_address: Option<&str>,
) -> Vec<String> {
    let mut args = vec!["--launch".to_string(), instance_id.trim().to_string()];
    if let Some(acc) = account_id.map(str::trim).filter(|s| !s.is_empty()) {
        args.push("--account".to_string());
        args.push(acc.to_string());
    }
    if let Some(srv) = server_address.map(str::trim).filter(|s| !s.is_empty()) {
        args.push("--server".to_string());
        args.push(srv.to_string());
    }
    args
}

#[cfg(not(target_os = "windows"))]
fn escape_desktop_exec_arg(arg: &str) -> String {
    // Per Freedesktop Desktop Entry Spec, only quote arguments containing whitespace
    // or reserved characters. Unnecessary quotes on the executable path can break
    // certain desktop parsers and cause ENOEXEC.
    const RESERVED: &[char] = &[
        ' ', '\t', '\n', '"', '\'', '\\', '>', '<', '~', '|', '&', ';', '$', '*', '?', '#', '(',
        ')', '`',
    ];
    let needs_quotes = arg.is_empty() || arg.chars().any(|c| RESERVED.contains(&c));
    let mut out = String::with_capacity(arg.len() + 4);
    if needs_quotes {
        out.push('"');
    }
    for ch in arg.chars() {
        match ch {
            '\\' | '"' | '$' | '`' if needs_quotes => {
                out.push('\\');
                out.push(ch);
            }
            '%' => out.push_str("%%"),
            _ => out.push(ch),
        }
    }
    if needs_quotes {
        out.push('"');
    }
    out
}

#[cfg(not(target_os = "windows"))]
fn render_desktop_entry(
    spec: &ShortcutSpec,
    launcher_exe: &Path,
    icon_path: Option<&Path>,
) -> String {
    let mut parts = vec![escape_desktop_exec_arg(&launcher_exe.to_string_lossy())];
    for arg in build_cli_launch_args(
        &spec.instance_id,
        spec.account_id.as_deref(),
        spec.server_address.as_deref(),
    ) {
        parts.push(escape_desktop_exec_arg(&arg));
    }
    let exec_line = parts.join(" ");
    let display_name = spec.shortcut_name.trim().replace(['\r', '\n'], " ");
    let comment = format!(
        "Launch {} with CrabMC",
        spec.instance_name.trim().replace(['\r', '\n'], " ")
    );
    let icon_line = icon_path
        .map(|p| format!("Icon={}\n", p.to_string_lossy().replace(['\r', '\n'], "")))
        .unwrap_or_default();
    let path_line = launcher_exe
        .parent()
        .map(|p| format!("Path={}\n", p.to_string_lossy().replace(['\r', '\n'], "")))
        .unwrap_or_default();

    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Version=1.0\n\
         Name={display_name}\n\
         Comment={comment}\n\
         Exec={exec_line}\n\
         {path_line}\
         {icon_line}\
         Terminal=false\n\
         Categories=Game;\n\
         StartupNotify=true\n\
         StartupWMClass=org.crablauncher.Crab\n"
    )
}

#[cfg(target_os = "windows")]
fn ensure_windows_ico(source_path: &Path, cache_dir: &Path, instance_id: &str) -> Option<PathBuf> {
    let img = image::open(source_path).ok()?;
    let resized = img
        .resize_exact(64, 64, image::imageops::FilterType::Lanczos3)
        .to_rgba8();
    let mut png_bytes = Vec::new();
    {
        let mut cursor = std::io::Cursor::new(&mut png_bytes);
        resized
            .write_to(&mut cursor, image::ImageFormat::Png)
            .ok()?;
    }
    // Minimal ICO container wrapping a 64x64 PNG image (supported since Windows Vista).
    let mut ico = Vec::with_capacity(22 + png_bytes.len());
    ico.extend_from_slice(&0u16.to_le_bytes()); // reserved
    ico.extend_from_slice(&1u16.to_le_bytes()); // type = ICO
    ico.extend_from_slice(&1u16.to_le_bytes()); // count = 1
    ico.push(64); // width
    ico.push(64); // height
    ico.push(0); // color palette
    ico.push(0); // reserved
    ico.extend_from_slice(&1u16.to_le_bytes()); // color planes
    ico.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
    ico.extend_from_slice(&(png_bytes.len() as u32).to_le_bytes());
    ico.extend_from_slice(&22u32.to_le_bytes()); // offset
    ico.extend_from_slice(&png_bytes);

    let _ = std::fs::create_dir_all(cache_dir);
    let safe_id: String = instance_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let ico_path = cache_dir.join(format!("shortcut-{safe_id}.ico"));
    std::fs::write(&ico_path, &ico).ok()?;
    Some(ico_path)
}

#[cfg(target_os = "windows")]
fn create_windows_lnk(
    target_lnk: &Path,
    launcher_exe: &Path,
    args: &[String],
    description: &str,
    icon_ico: Option<&Path>,
) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        core::{Interface, HSTRING, PCWSTR},
        Win32::System::Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER,
            COINIT_APARTMENTTHREADED,
        },
        Win32::UI::Shell::{IShellLinkW, ShellLink},
    };

    fn quote_win_arg(s: &str) -> String {
        if s.contains(' ') || s.contains('"') {
            format!("\"{}\"", s.replace('"', "\\\""))
        } else {
            s.to_string()
        }
    }

    let args_str = args
        .iter()
        .map(|a| quote_win_arg(a))
        .collect::<Vec<_>>()
        .join(" ");

    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let result = (|| -> Result<()> {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| LauncherError::Launch(format!("IShellLinkW init failed: {e}")))?;
            let exe_h = HSTRING::from(launcher_exe.as_os_str());
            link.SetPath(PCWSTR(exe_h.as_ptr()))
                .map_err(|e| LauncherError::Launch(format!("SetPath failed: {e}")))?;

            let args_h = HSTRING::from(args_str.as_str());
            link.SetArguments(PCWSTR(args_h.as_ptr()))
                .map_err(|e| LauncherError::Launch(format!("SetArguments failed: {e}")))?;

            let desc_h = HSTRING::from(description);
            let _ = link.SetDescription(PCWSTR(desc_h.as_ptr()));

            if let Some(work_dir) = launcher_exe.parent() {
                let wd_h = HSTRING::from(work_dir.as_os_str());
                let _ = link.SetWorkingDirectory(PCWSTR(wd_h.as_ptr()));
            }

            if let Some(ico) = icon_ico {
                let ico_h = HSTRING::from(ico.as_os_str());
                let _ = link.SetIconLocation(PCWSTR(ico_h.as_ptr()), 0);
            }

            let persist: IPersistFile = link
                .cast()
                .map_err(|e| LauncherError::Launch(format!("IPersistFile cast failed: {e}")))?;
            let mut wide: Vec<u16> = target_lnk.as_os_str().encode_wide().collect();
            wide.push(0);
            persist
                .Save(PCWSTR(wide.as_ptr()), true)
                .map_err(|e| LauncherError::Launch(format!("Saving .lnk shortcut failed: {e}")))?;
            Ok(())
        })();
        CoUninitialize();
        result
    }
}

/// Creates a native OS shortcut (`.desktop` on Linux, `.lnk` on Windows) for the given instance.
pub fn create_instance_shortcut(spec: &ShortcutSpec) -> Result<ShortcutCreated> {
    if spec.shortcut_name.trim().is_empty() {
        return Err(LauncherError::Launch(
            "Shortcut name cannot be empty.".to_string(),
        ));
    }
    if spec.instance_id.trim().is_empty() {
        return Err(LauncherError::Launch(
            "Instance ID cannot be empty.".to_string(),
        ));
    }

    let target_path = resolve_shortcut_target_path(&spec.shortcut_name, &spec.destination)?;
    if let Some(parent) = target_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            LauncherError::Launch(format!(
                "Could not create shortcut directory '{}': {e}",
                parent.display()
            ))
        })?;
    }

    let launcher_exe = resolve_launcher_executable()?;

    #[cfg(not(target_os = "windows"))]
    {
        let content = render_desktop_entry(spec, &launcher_exe, spec.icon_source_path.as_deref());
        std::fs::write(&target_path, content).map_err(|e| {
            LauncherError::Launch(format!(
                "Failed to write desktop shortcut '{}': {e}",
                target_path.display()
            ))
        })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(&target_path)
                .map_err(|e| LauncherError::Launch(format!("Failed to read permissions: {e}")))?
                .permissions();
            perms.set_mode(0o755);
            let _ = std::fs::set_permissions(&target_path, perms);
        }
        // Best-effort mark as trusted on GNOME desktops (desktop-icons-ng / Nautilus).
        #[cfg(target_os = "linux")]
        {
            let _ = std::process::Command::new("gio")
                .args(["set", "-t", "string"])
                .arg(&target_path)
                .args(["metadata::trusted", "true"])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        }
    }

    #[cfg(target_os = "windows")]
    {
        let args = build_cli_launch_args(
            &spec.instance_id,
            spec.account_id.as_deref(),
            spec.server_address.as_deref(),
        );
        let icon_ico = spec
            .icon_source_path
            .as_deref()
            .and_then(|src| ensure_windows_ico(src, &spec.icon_cache_dir, &spec.instance_id));
        let desc = format!("Launch {} with CrabMC", spec.instance_name.trim());
        create_windows_lnk(
            &target_path,
            &launcher_exe,
            &args,
            &desc,
            icon_ico.as_deref(),
        )?;
    }

    Ok(ShortcutCreated { path: target_path })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_shortcut_filename_removes_invalid_chars() {
        assert_eq!(sanitize_shortcut_filename("My:Pack/1.21*"), "My_Pack_1.21_");
        assert_eq!(sanitize_shortcut_filename("   ...  "), "CrabMC Instance");
    }

    #[test]
    fn build_cli_launch_args_includes_optional_flags_without_credentials() {
        let args =
            build_cli_launch_args("inst-123", Some("acc-456"), Some("play.example.com:25565"));
        assert_eq!(
            args,
            vec![
                "--launch",
                "inst-123",
                "--account",
                "acc-456",
                "--server",
                "play.example.com:25565"
            ]
        );
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn create_linux_desktop_shortcut_sets_executable_bit() {
        let dir = tempfile::tempdir().unwrap();
        let spec = ShortcutSpec {
            shortcut_name: "Survival 1.21".into(),
            instance_id: "inst-abc".into(),
            instance_name: "Survival 1.21".into(),
            destination: ShortcutDestination::CustomDir(dir.path().to_path_buf()),
            account_id: Some("uuid-1".into()),
            server_address: Some("mc.hypixel.net".into()),
            icon_source_path: None,
            icon_cache_dir: dir.path().to_path_buf(),
        };
        let created = create_instance_shortcut(&spec).unwrap();
        assert!(created.path.is_file());
        let text = std::fs::read_to_string(&created.path).unwrap();
        assert!(text.contains("[Desktop Entry]"));
        assert!(text.contains("Name=Survival 1.21"));
        assert!(text.contains("--launch"));
        assert!(text.contains("inst-abc"));
        assert!(text.contains("--account"));
        assert!(text.contains("uuid-1"));
        assert!(text.contains("--server"));
        assert!(text.contains("mc.hypixel.net"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&created.path)
                .unwrap()
                .permissions()
                .mode();
            assert_ne!(mode & 0o111, 0);
        }
    }
}
