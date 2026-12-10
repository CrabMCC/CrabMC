use crab_launcher::core::themes::loader::{import_theme_zip, load_theme_by_id};
use crab_launcher::core::themes::model::{RgbaColor, ThemeEffect};
use std::io::Write;

#[test]
fn cosmos_inherits_the_entire_crab_black_palette_and_geometry() {
    let folder = tempfile::tempdir().unwrap();
    let black = load_theme_by_id("amoled", folder.path());
    let mut cosmos = load_theme_by_id("cosmos", folder.path());

    assert_eq!(cosmos.name, "Cosmos");
    assert_eq!(cosmos.bg_primary, RgbaColor::parse_hex("#000000").unwrap());
    let [ThemeEffect::Stars(stars)] = cosmos.effects.as_slice() else {
        panic!("Cosmos must declare a star field");
    };
    assert_eq!((stars.min_size, stars.max_size), (1, 2));

    cosmos.id = black.id.clone();
    cosmos.name = black.name.clone();
    cosmos.version = black.version.clone();
    cosmos.effects.clear();
    assert_eq!(cosmos, black);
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
base = "cosmos"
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
