use crate::core::themes::model::{ResolvedTheme, RgbaColor, ThemeEffect, ThemeManifest};
use crate::error::{LauncherError, Result};
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use tracing::warn;

struct BuiltinTheme {
    id: &'static str,
    manifest: &'static str,
    effects: &'static [(&'static str, &'static str)],
}

macro_rules! builtin_theme {
    ($id:literal $(, $effect:literal)*) => {
        BuiltinTheme {
            id: $id,
            manifest: include_str!(concat!("../../../resources/themes/", $id, "/theme.toml")),
            effects: &[$(($effect, include_str!(concat!("../../../resources/themes/", $id, "/", $effect)))),*],
        }
    };
}

// The catalog order is also the presentation order for built-in themes.
const BUILTIN_THEMES: &[BuiltinTheme] = &[
    builtin_theme!("crab-light"),
    builtin_theme!("crab-dark"),
    builtin_theme!("amoled"),
    builtin_theme!("breeze"),
];

fn fallback_builtin_for_migrated_theme(theme_id: &str) -> Option<&'static str> {
    match theme_id {
        "warm-paper" => Some("crab-light"),
        "obsidian" => Some("amoled"),
        "evergreen" | "nord" | "legacy" | "deep-dark" | "vice" | "graphite"
        | "catppuccin-mocha" | "tokyo-night" | "gruvbox" => Some("crab-dark"),
        _ => None,
    }
}

fn safe_relative_path(path: &str) -> bool {
    !path.is_empty()
        && !path.contains(['\\', ':'])
        && Path::new(path)
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
}

fn read_effect(entry: &RawThemeEntry, path: &str) -> Option<ThemeEffect> {
    use std::io::Read;

    if !safe_relative_path(path) {
        return None;
    }
    let mut text = String::new();
    let source = if let Some(dir) = &entry.source_dir {
        let dir = dir.canonicalize().ok()?;
        let file = dir.join(path).canonicalize().ok()?;
        if !file.starts_with(&dir) || !file.is_file() {
            return None;
        }
        std::fs::File::open(file)
            .ok()?
            .take(8193)
            .read_to_string(&mut text)
            .ok()?;
        if text.len() > 8192 {
            return None;
        }
        &text
    } else {
        BUILTIN_THEMES
            .iter()
            .find(|theme| theme.id == entry.manifest.metadata.id)?
            .effects
            .iter()
            .find(|(asset, _)| *asset == path)?
            .1
    };
    let effect = toml::from_str(source).ok()?;
    match &effect {
        ThemeEffect::Stars(stars)
            if (1..=24).contains(&stars.density)
                && (1..=4).contains(&stars.min_size)
                && (stars.min_size..=4).contains(&stars.max_size)
                && (stars.min_opacity..=100).contains(&stars.max_opacity)
                && (800..=30_000).contains(&stars.min_duration_ms)
                && (stars.min_duration_ms..=30_000).contains(&stars.max_duration_ms)
                && RgbaColor::parse_hex(&stars.color).is_some() =>
        {
            Some(effect)
        }
        _ => None,
    }
}

struct RawThemeEntry {
    manifest: ThemeManifest,
    is_builtin: bool,
    source_dir: Option<PathBuf>,
}

/// Carrega rapidamente apenas o tema ativo (e sua cadeia `base`, se houver),
/// evitando fazer parse de todos os 14+ manifestos TOML durante a inicialização.
pub fn load_theme_by_id(theme_id: &str, user_themes_dir: &Path) -> ResolvedTheme {
    if let Some(theme) = BUILTIN_THEMES.iter().find(|theme| theme.id == theme_id)
        && let Ok(manifest) = parse_and_validate_manifest(theme.manifest)
    {
        let mut raw_map = HashMap::new();
        let base_id = manifest.metadata.base.clone();
        raw_map.insert(
            manifest.metadata.id.clone(),
            RawThemeEntry {
                manifest,
                is_builtin: true,
                source_dir: None,
            },
        );
        // Carrega apenas a cadeia de `base` referenciada pelo tema ativo.
        let mut cursor = base_id;
        while let Some(next_base) = cursor {
            if raw_map.contains_key(&next_base) {
                break;
            }
            if let Some(theme) = BUILTIN_THEMES.iter().find(|theme| theme.id == next_base)
                && let Ok(base_manifest) = parse_and_validate_manifest(theme.manifest)
            {
                cursor = base_manifest.metadata.base.clone();
                raw_map.insert(
                    base_manifest.metadata.id.clone(),
                    RawThemeEntry {
                        manifest: base_manifest,
                        is_builtin: true,
                        source_dir: None,
                    },
                );
                continue;
            }
            break;
        }
        let mut visited = HashSet::new();
        if let Ok(resolved) = resolve_theme_recursive(theme_id, &raw_map, &mut visited) {
            return resolved;
        }
    }

    // Fallback completo para temas customizados do usuário (que podem herdar de qualquer tema).
    if let Some(custom) = discover_and_load_themes(user_themes_dir)
        .into_iter()
        .find(|t| t.id == theme_id)
    {
        return custom;
    }

    if let Some(fallback_id) = fallback_builtin_for_migrated_theme(theme_id) {
        return load_theme_by_id(fallback_id, user_themes_dir);
    }

    ResolvedTheme::default()
}

/// Descobre todos os temas oficiais embutidos e temas personalizados em `<data_dir>/themes/`,
/// resolvendo herança (`base`), validando cores/caminhos e detectando ciclos.
pub fn discover_and_load_themes(user_themes_dir: &Path) -> Vec<ResolvedTheme> {
    let mut raw_map: HashMap<String, RawThemeEntry> = HashMap::new();

    // 1. Temas oficiais embutidos no binário
    for theme in BUILTIN_THEMES {
        match parse_and_validate_manifest(theme.manifest) {
            Ok(manifest) => {
                raw_map.insert(
                    manifest.metadata.id.clone(),
                    RawThemeEntry {
                        manifest,
                        is_builtin: true,
                        source_dir: None,
                    },
                );
            }
            Err(err) => warn!(theme = theme.id, "Failed to parse builtin theme: {err}"),
        }
    }

    // 2. Temas personalizados do usuário (subpastas com theme.toml OU arquivos .toml avulsos)
    if user_themes_dir.is_dir()
        && let Ok(entries) = std::fs::read_dir(user_themes_dir)
    {
        for entry in entries.flatten() {
            let path = entry.path();
            let (manifest_path, source_dir) = if path.is_dir() {
                (path.join("theme.toml"), path)
            } else if path.is_file()
                && path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("toml"))
            {
                (path, user_themes_dir.to_path_buf())
            } else {
                continue;
            };
            if !manifest_path.is_file() {
                continue;
            }
            match std::fs::read_to_string(&manifest_path)
                .ok()
                .and_then(|s| parse_and_validate_manifest(&s).ok())
            {
                Some(manifest) => {
                    if raw_map.contains_key(&manifest.metadata.id) {
                        warn!(
                            "Skipping custom theme with duplicate ID '{}' at {}",
                            manifest.metadata.id,
                            manifest_path.display()
                        );
                        continue;
                    }
                    raw_map.insert(
                        manifest.metadata.id.clone(),
                        RawThemeEntry {
                            manifest,
                            is_builtin: false,
                            source_dir: Some(source_dir),
                        },
                    );
                }
                None => {
                    warn!(
                        "Skipping invalid custom theme manifest at {}",
                        manifest_path.display()
                    );
                }
            }
        }
    }

    let mut resolved = Vec::new();
    for id in raw_map.keys() {
        let mut visited = HashSet::new();
        if let Ok(theme) = resolve_theme_recursive(id, &raw_map, &mut visited) {
            resolved.push(theme);
        }
    }

    resolved.sort_by(|a, b| {
        let position = |id: &str| {
            BUILTIN_THEMES
                .iter()
                .position(|theme| theme.id == id)
                .unwrap_or(BUILTIN_THEMES.len())
        };
        position(&a.id)
            .cmp(&position(&b.id))
            .then_with(|| a.name.cmp(&b.name))
    });
    resolved
}

/// Faz parse e valida um manifesto TOML (proteção contra path traversal e valores inválidos).
pub fn parse_and_validate_manifest(toml_str: &str) -> Result<ThemeManifest> {
    let manifest: ThemeManifest = toml::from_str(toml_str)
        .map_err(|err| LauncherError::UnsafePath(format!("Invalid theme.toml: {err}")))?;

    if manifest.metadata.id.trim().is_empty() || manifest.metadata.name.trim().is_empty() {
        return Err(LauncherError::UnsafePath(
            "Theme metadata id and name are required.".to_string(),
        ));
    }

    if let Some(wp) = &manifest.wallpaper
        && !wp.path.is_empty()
    {
        let p = Path::new(&wp.path);
        if p.is_absolute()
            || p.components().any(|c| {
                matches!(
                    c,
                    Component::ParentDir | Component::RootDir | Component::Prefix(_)
                )
            })
        {
            return Err(LauncherError::UnsafePath(format!(
                "Unsafe wallpaper path in theme '{}': {}",
                manifest.metadata.id, wp.path
            )));
        }
    }

    Ok(manifest)
}

fn resolve_theme_recursive(
    id: &str,
    map: &HashMap<String, RawThemeEntry>,
    visited: &mut HashSet<String>,
) -> Result<ResolvedTheme> {
    if !visited.insert(id.to_string()) {
        return Err(LauncherError::UnsafePath(format!(
            "Circular theme inheritance detected at '{id}'"
        )));
    }

    let entry = map
        .get(id)
        .ok_or_else(|| LauncherError::UnsafePath(format!("Theme '{id}' not found")))?;

    let mut base = if let Some(base_id) = &entry.manifest.metadata.base {
        resolve_theme_recursive(base_id, map, visited)?
    } else {
        ResolvedTheme::default()
    };

    base.id = entry.manifest.metadata.id.clone();
    base.name = entry.manifest.metadata.name.clone();
    base.author = entry.manifest.metadata.author.clone();
    base.version = entry.manifest.metadata.version.clone();
    base.description = entry.manifest.metadata.description.clone();
    base.is_builtin = entry.is_builtin;
    base.source_dir = entry.source_dir.clone();

    if let Some(paths) = &entry.manifest.metadata.effects {
        base.effects = paths
            .iter()
            .take(4)
            .filter_map(|path| {
                let effect = read_effect(entry, path);
                if effect.is_none() {
                    warn!(
                        theme = id,
                        effect = path,
                        "Ignoring missing or invalid theme effect"
                    );
                }
                effect
            })
            .collect();
    }

    let c = &entry.manifest.colors;
    apply_color(&mut base.bg_primary, c.background.as_deref());
    apply_color(&mut base.bg_secondary, c.surface.as_deref());
    apply_color(&mut base.bg_interactive, c.surface_elevated.as_deref());
    apply_color(&mut base.bg_interactive_hover, c.hover.as_deref());
    apply_color(&mut base.bg_interactive_pressed, c.pressed.as_deref());
    apply_color(&mut base.border, c.border.as_deref());
    apply_color(&mut base.border_subtle, c.border_subtle.as_deref());
    apply_color(&mut base.accent, c.accent.as_deref());
    apply_color(&mut base.accent_hover, c.accent_hover.as_deref());
    apply_color(&mut base.accent_pressed, c.accent_pressed.as_deref());
    apply_color(&mut base.accent_muted, c.accent_muted.as_deref());
    apply_color(&mut base.text_on_accent, c.accent_foreground.as_deref());
    apply_color(&mut base.text_primary, c.text_primary.as_deref());
    apply_color(&mut base.text_secondary, c.text_secondary.as_deref());
    apply_color(&mut base.text_disabled, c.text_disabled.as_deref());
    apply_color(&mut base.danger, c.danger.as_deref());
    apply_color(&mut base.success, c.success.as_deref());
    apply_color(&mut base.warning_text, c.warning.as_deref());
    apply_color(&mut base.repair_accent, c.repair_accent.as_deref());
    apply_color(&mut base.console_bg, c.console_bg.as_deref());
    if let Some(adaptive) = c.adaptive_status_colors {
        base.adaptive_status_colors = adaptive;
    }

    if let Some(radius) = entry.manifest.geometry.border_radius {
        base.border_radius = radius.min(12);
    }

    Ok(base)
}

fn apply_color(target: &mut RgbaColor, hex: Option<&str>) {
    if let Some(h) = hex
        && let Some(parsed) = RgbaColor::parse_hex(h)
    {
        *target = parsed;
    }
}

#[derive(Debug, Clone)]
pub struct ThemeZipPreview {
    pub id: String,
    pub name: String,
    pub author: String,
    pub version: String,
    pub palette: [RgbaColor; 6],
    pub preview_image: Option<image::RgbaImage>,
}

/// Validates a theme `.zip` archive without installing it and extracts its display metadata,
/// resolved color swatches, and optional `preview.png` image.
pub fn inspect_theme_zip(
    zip_path: &Path,
    user_themes_dir: &Path,
) -> std::result::Result<ThemeZipPreview, String> {
    let file = std::fs::File::open(zip_path).map_err(|e| format!("Failed to open ZIP: {e}"))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("Invalid theme ZIP: {e}"))?;

    let mut manifest_raw: Option<String> = None;
    let mut root_prefix = String::new();
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("ZIP read error: {e}"))?;
        let name = entry.name().replace('\\', "/");
        if name == "theme.toml" || name.ends_with("/theme.toml") {
            let mut s = String::new();
            std::io::Read::read_to_string(&mut entry, &mut s)
                .map_err(|e| format!("Failed to read theme.toml: {e}"))?;
            if let Some(idx) = name.rfind("theme.toml") {
                root_prefix = name[..idx].to_string();
            }
            manifest_raw = Some(s);
            break;
        }
    }

    let raw = manifest_raw.ok_or_else(|| "ZIP does not contain theme.toml".to_string())?;
    let manifest: ThemeManifest =
        toml::from_str(&raw).map_err(|e| format!("Invalid theme.toml: {e}"))?;
    let safe_id: String = manifest
        .metadata
        .id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    if safe_id.is_empty() {
        return Err("Theme metadata.id is empty or invalid".into());
    }

    let mut preview_bytes: Option<Vec<u8>> = None;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("ZIP read error: {e}"))?;
        let name = entry.name().replace('\\', "/");
        let Some(rel) = name.strip_prefix(&root_prefix) else {
            continue;
        };
        if rel.is_empty() || rel.ends_with('/') {
            continue;
        }
        if !safe_relative_path(rel) {
            return Err(format!("Unsafe path inside theme ZIP: {rel}"));
        }
        if rel.eq_ignore_ascii_case("preview.png") && entry.size() <= 4 * 1024 * 1024 {
            let mut buf = Vec::with_capacity(entry.size() as usize);
            if std::io::Read::read_to_end(&mut entry, &mut buf).is_ok() {
                preview_bytes = Some(buf);
            }
        }
    }

    // Resolve palette against base theme (if any) so inherited colors are accurate.
    let mut resolved = if let Some(ref base_id) = manifest.metadata.base {
        load_theme_by_id(base_id, user_themes_dir)
    } else {
        ResolvedTheme::default()
    };
    let c = &manifest.colors;
    apply_color(&mut resolved.bg_primary, c.background.as_deref());
    apply_color(&mut resolved.bg_secondary, c.surface.as_deref());
    apply_color(&mut resolved.border, c.border.as_deref());
    apply_color(&mut resolved.accent, c.accent.as_deref());
    apply_color(&mut resolved.text_primary, c.text_primary.as_deref());
    apply_color(&mut resolved.text_secondary, c.text_secondary.as_deref());

    let preview_image = preview_bytes.and_then(|bytes| {
        image::load_from_memory(&bytes).ok().map(|img| {
            let resized = if img.width() > 380 || img.height() > 220 {
                img.thumbnail(380, 220)
            } else {
                img
            };
            resized.to_rgba8()
        })
    });

    Ok(ThemeZipPreview {
        id: safe_id,
        name: manifest.metadata.name,
        author: manifest.metadata.author,
        version: manifest.metadata.version,
        palette: [
            resolved.bg_primary,
            resolved.bg_secondary,
            resolved.border,
            resolved.accent,
            resolved.text_primary,
            resolved.text_secondary,
        ],
        preview_image,
    })
}

/// Importa um tema personalizado em formato `.zip` contendo `theme.toml` para `user_themes_dir`.
pub fn import_theme_zip(
    zip_path: &Path,
    user_themes_dir: &Path,
) -> std::result::Result<String, String> {
    let file = std::fs::File::open(zip_path).map_err(|e| format!("Failed to open ZIP: {e}"))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("Invalid theme ZIP: {e}"))?;

    let mut manifest_raw: Option<String> = None;
    let mut root_prefix = String::new();
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("ZIP read error: {e}"))?;
        let name = entry.name().replace('\\', "/");
        if name == "theme.toml" || name.ends_with("/theme.toml") {
            let mut s = String::new();
            std::io::Read::read_to_string(&mut entry, &mut s)
                .map_err(|e| format!("Failed to read theme.toml: {e}"))?;
            if let Some(idx) = name.rfind("theme.toml") {
                root_prefix = name[..idx].to_string();
            }
            manifest_raw = Some(s);
            break;
        }
    }

    let raw = manifest_raw.ok_or_else(|| "ZIP does not contain theme.toml".to_string())?;
    let manifest: ThemeManifest =
        toml::from_str(&raw).map_err(|e| format!("Invalid theme.toml: {e}"))?;
    let safe_id: String = manifest
        .metadata
        .id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    if safe_id.is_empty() {
        return Err("Theme metadata.id is empty or invalid".into());
    }

    let dest_dir = user_themes_dir.join(&safe_id);
    std::fs::create_dir_all(&dest_dir)
        .map_err(|e| format!("Failed to create theme directory: {e}"))?;

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("ZIP read error: {e}"))?;
        let name = entry.name().replace('\\', "/");
        let Some(rel) = name.strip_prefix(&root_prefix) else {
            continue;
        };
        if rel.is_empty() || rel.ends_with('/') {
            continue;
        }
        let rel_path = Path::new(rel);
        if !safe_relative_path(rel) {
            return Err(format!("Unsafe path inside theme ZIP: {rel}"));
        }
        let target = dest_dir.join(rel_path);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create directory: {e}"))?;
        }
        let mut out =
            std::fs::File::create(&target).map_err(|e| format!("Failed to create file: {e}"))?;
        std::io::copy(&mut entry, &mut out).map_err(|e| format!("Failed to extract file: {e}"))?;
    }

    Ok(safe_id)
}
