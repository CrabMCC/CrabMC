#[cfg(target_os = "linux")]
use crate::error::LauncherError;
use crate::error::Result;
#[cfg(target_os = "linux")]
use std::path::PathBuf;

pub const APP_ID: &str = "org.crablauncher.Crab";

/// Instala os ícones e o arquivo `.desktop` no diretório XDG do usuário
/// (`~/.local/share/icons/hicolor/...` e `~/.local/share/applications/`), sem exigir root.
/// Ignora execuções dentro de AppImage ou instalações de sistema para não gerar atalhos quebrados.
#[cfg(target_os = "linux")]
pub fn ensure_linux_desktop_integration(
    icon_png_bytes: &[u8],
    icon_svg_bytes: &[u8],
) -> Result<()> {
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

    let data_home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .ok_or(LauncherError::DirectoriesUnavailable)?;

    let png_dir = data_home.join("icons/hicolor/256x256/apps");
    let svg_dir = data_home.join("icons/hicolor/scalable/apps");
    let apps_dir = data_home.join("applications");

    for dir in [&png_dir, &svg_dir, &apps_dir] {
        std::fs::create_dir_all(dir).map_err(|source| LauncherError::Io {
            path: dir.clone(),
            source,
        })?;
    }

    let png_path = png_dir.join(format!("{APP_ID}.png"));
    std::fs::write(&png_path, icon_png_bytes).map_err(|source| LauncherError::Io {
        path: png_path,
        source,
    })?;

    let svg_path = svg_dir.join(format!("{APP_ID}.svg"));
    std::fs::write(&svg_path, icon_svg_bytes).map_err(|source| LauncherError::Io {
        path: svg_path,
        source,
    })?;

    let exec_path = current_exe
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "crab-launcher".to_string());

    let desktop_content = format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Crab Launcher\n\
         Comment=A fast, minimalist Minecraft launcher\n\
         Exec=\"{exec_path}\"\n\
         Icon={APP_ID}\n\
         Terminal=false\n\
         Categories=Game;\n\
         StartupWMClass={APP_ID}\n"
    );

    let desktop_path = apps_dir.join(format!("{APP_ID}.desktop"));
    std::fs::write(&desktop_path, desktop_content).map_err(|source| LauncherError::Io {
        path: desktop_path,
        source,
    })?;

    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub fn ensure_linux_desktop_integration(
    _icon_png_bytes: &[u8],
    _icon_svg_bytes: &[u8],
) -> Result<()> {
    Ok(())
}
