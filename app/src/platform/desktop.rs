#[cfg(target_os = "linux")]
use crate::error::LauncherError;
use crate::error::Result;
#[cfg(target_os = "linux")]
use std::path::PathBuf;

pub const APP_ID: &str = "org.crablauncher.Crab";

/// Instala os ícones no diretório hicolor do usuário (`~/.local/share/icons/hicolor/...`)
/// e, fora de AppImage ou instalações de sistema, o arquivo `.desktop` em `~/.local/share/applications/`.
/// Mantém o nome de processo `crabrun` associado ao ícone oficial do CrabMC no GNOME System Monitor.
#[cfg(target_os = "linux")]
pub fn ensure_linux_desktop_integration(
    icon_png_bytes: &[u8],
    icon_svg_bytes: &[u8],
) -> Result<()> {
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .ok_or(LauncherError::DirectoriesUnavailable)?;

    let png_dir = data_home.join("icons/hicolor/256x256/apps");
    let svg_dir = data_home.join("icons/hicolor/scalable/apps");

    for dir in [&png_dir, &svg_dir] {
        std::fs::create_dir_all(dir).map_err(|source| LauncherError::Io {
            path: dir.clone(),
            source,
        })?;
    }

    let mut icons_changed = false;

    for icon_name in [APP_ID, "crabrun", "crabmc"] {
        let png_path = png_dir.join(format!("{icon_name}.png"));
        icons_changed |= write_if_changed(&png_path, icon_png_bytes)?;

        let svg_path = svg_dir.join(format!("{icon_name}.svg"));
        icons_changed |= write_if_changed(&svg_path, icon_svg_bytes)?;
    }

    if icons_changed {
        let hicolor_dir = data_home.join("icons/hicolor");
        let _ = std::process::Command::new("gtk-update-icon-cache")
            .args(["-q", "-f", "-t"])
            .arg(&hicolor_dir)
            .status();
    }

    // Ignora escrita de .desktop dentro de AppImage ou instalações de sistema para não gerar atalhos quebrados.
    if std::env::var_os("APPIMAGE").is_some() {
        return Ok(());
    }

    let current_exe = std::env::current_exe().ok();
    if let Some(ref exe) = current_exe {
        let raw = exe.to_string_lossy();
        if raw.starts_with("/tmp/.mount_") || raw.starts_with("/usr/") || raw.starts_with("/app/") {
            return Ok(());
        }
    }

    let apps_dir = data_home.join("applications");
    std::fs::create_dir_all(&apps_dir).map_err(|source| LauncherError::Io {
        path: apps_dir.clone(),
        source,
    })?;

    let exec_path = current_exe
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "crabrun".to_string());
    let exec_escaped = if exec_path.contains(' ') {
        format!("\"{exec_path}\"")
    } else {
        exec_path.clone()
    };

    let desktop_content = format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=CrabMC\n\
         GenericName=Minecraft Launcher\n\
         Comment=A fast, minimalist Minecraft launcher\n\
         TryExec={exec_path}\n\
         Exec={exec_escaped}\n\
         Icon={APP_ID}\n\
         Terminal=false\n\
         Categories=Game;\n\
         StartupWMClass={APP_ID}\n\
         StartupNotify=true\n"
    );

    let desktop_path = apps_dir.join(format!("{APP_ID}.desktop"));
    let desktop_changed = write_if_changed(&desktop_path, desktop_content.as_bytes())?;

    if desktop_changed {
        let _ = std::process::Command::new("update-desktop-database")
            .arg(&apps_dir)
            .status();
    }

    Ok(())
}

#[cfg(target_os = "linux")]
fn write_if_changed(path: &std::path::Path, content: &[u8]) -> Result<bool> {
    if let Ok(existing) = std::fs::read(path)
        && existing == content
    {
        return Ok(false);
    }
    std::fs::write(path, content).map_err(|source| LauncherError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    Ok(true)
}

#[cfg(not(target_os = "linux"))]
pub fn ensure_linux_desktop_integration(
    _icon_png_bytes: &[u8],
    _icon_svg_bytes: &[u8],
) -> Result<()> {
    Ok(())
}
