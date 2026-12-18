use crab_launcher::core::themes::loader::{import_theme_zip, load_theme_by_id};
use crab_launcher::core::themes::model::{RgbaColor, ThemeEffect};
use std::io::Write;

#[test]
fn obsidian_uses_true_amoled_black_with_purple_accents_and_borders() {
    let folder = tempfile::tempdir().unwrap();
    let obsidian = load_theme_by_id("obsidian", folder.path());

    assert_eq!(obsidian.id, "obsidian");
    assert_eq!(obsidian.name, "Obsidian");
    assert_eq!(
        obsidian.bg_primary,
        RgbaColor::parse_hex("#000000").unwrap()
    );
    assert_eq!(
        obsidian.bg_secondary,
        RgbaColor::parse_hex("#000000").unwrap()
    );
    assert_eq!(obsidian.accent, RgbaColor::parse_hex("#a855f7").unwrap());
    assert_eq!(obsidian.border, RgbaColor::parse_hex("#6d42b8").unwrap());
    assert!(obsidian.effects.is_empty());
}

#[test]
fn imported_themes_load_supported_effects_and_ignore_invalid_files() {
    let folder = tempfile::tempdir().unwrap();
    let zip = folder.path().join("theme.zip");
    let mut writer = zip::ZipWriter::new(std::fs::File::create(&zip).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    for (name, data) in [
        (
            "example/theme.toml",
            r#"
[metadata]
id = "effect-test"
name = "Effect Test"
base = "amoled"
effects = ["assets/stars.toml", "assets/unknown.toml", "missing.toml", "../outside.toml"]
"#,
        ),
        (
            "example/assets/stars.toml",
            r##"
type = "stars"
density = 4
color = "#cad0ff"
min_size = 1
max_size = 2
min_opacity = 5
max_opacity = 30
min_duration_ms = 3000
max_duration_ms = 8000
"##,
        ),
        ("example/assets/unknown.toml", "type = \"script\""),
    ] {
        writer.start_file(name, options).unwrap();
        writer.write_all(data.as_bytes()).unwrap();
    }
    writer.finish().unwrap();

    assert_eq!(
        import_theme_zip(&zip, folder.path()).unwrap(),
        "effect-test"
    );
    let loaded = load_theme_by_id("effect-test", folder.path());
    let [ThemeEffect::Stars(stars)] = loaded.effects.as_slice() else {
        panic!("Only the supported effect declared by the imported theme must load");
    };
    assert_eq!(stars.density, 4);
    assert_eq!(stars.color, "#cad0ff");
}
