use crab_launcher::core::auth::account::{LaunchCredentials, offline_player_uuid};
use crab_launcher::core::config::LauncherConfig;
use crab_launcher::core::icon_packs::{
    THEMED_ICON_KEYS, builtin_icon_svg_bytes, discover_icon_packs,
};
use crab_launcher::core::instance::{
    EffectiveInstanceSettings, InstanceMetadata, InstanceOverrides,
};
use crab_launcher::core::launch::planner::build_launch_plan_with_options;
use crab_launcher::core::minecraft::libraries::TargetPlatform;
use crab_launcher::core::minecraft::metadata::{
    ArgumentEntry, ArgumentValue, AssetIndexRef, DownloadArtifact, LibraryRule, RuleAction,
    VersionArguments, VersionDownloads, VersionMetadata,
};
use crab_launcher::core::themes::loader::discover_and_load_themes;
use crab_launcher::core::version::VersionType;
use crab_launcher::platform::paths::AppPaths;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

fn test_paths(tmp: &TempDir) -> AppPaths {
    AppPaths {
        data_dir: tmp.path().join("data"),
        config_dir: tmp.path().join("config"),
        cache_dir: tmp.path().join("cache"),
        instances_override: None,
        icons_override: None,
        mods_override: None,
        runtimes_override: None,
        skins_override: None,
        downloads_override: None,
    }
}

#[test]
fn themes_remove_crab_team_and_include_evergreen_and_warm_paper() {
    let tmp = TempDir::new().unwrap();
    let themes = discover_and_load_themes(tmp.path());
    assert!(
        themes.iter().any(|t| t.id == "evergreen"),
        "Evergreen theme must be discovered"
    );
    assert!(
        themes.iter().any(|t| t.id == "warm-paper"),
        "Warm Paper theme must be discovered"
    );
    assert!(themes.len() >= 9);

    for entry in std::fs::read_dir("resources/themes").unwrap().flatten() {
        let toml_path = entry.path().join("theme.toml");
        if toml_path.is_file() {
            let content = std::fs::read_to_string(&toml_path).unwrap();
            assert!(
                !content.contains("Crab Team"),
                "{} still contains 'Crab Team'",
                toml_path.display()
            );
        }
    }
}

#[test]
fn all_five_icon_packs_embed_every_themed_icon_svg() {
    let tmp = TempDir::new().unwrap();
    let packs = discover_icon_packs(tmp.path());
    let ids: Vec<&str> = packs.iter().map(|p| p.id.as_str()).collect();
    for expected in [
        "lucide",
        "lucide-dark",
        "phosphor-fill",
        "tabler",
        "fluent-system",
    ] {
        assert!(
            ids.contains(&expected),
            "Missing builtin icon pack: {expected}"
        );
        for key in THEMED_ICON_KEYS {
            let bytes = builtin_icon_svg_bytes(expected, key)
                .unwrap_or_else(|| panic!("Missing icon '{key}' in pack '{expected}'"));
            let text = std::str::from_utf8(bytes).unwrap();
            assert!(text.contains("<svg"), "Invalid SVG for '{expected}/{key}'");
        }
    }

    for key in [
        "box",
        "network",
        "blocks",
        "package",
        "images",
        "notebook-pen",
        "globe",
        "server",
        "camera",
    ] {
        let mut artwork = std::collections::HashSet::new();
        for pack in ["lucide", "phosphor-fill", "tabler", "fluent-system"] {
            let svg = builtin_icon_svg_bytes(pack, key).unwrap();
            assert!(artwork.insert(svg), "{pack} must provide its own {key} SVG");
        }
    }
}

#[test]
fn launch_demo_and_offline_modes_produce_correct_game_arguments() {
    let tmp = TempDir::new().unwrap();
    let paths = test_paths(&tmp);
    let inst = InstanceMetadata::new("Test", "1.21.4", VersionType::Release, "Test").unwrap();
    std::fs::create_dir_all(paths.instance_dir(&inst.dir_name)).unwrap();

    let mut demo_features = HashMap::new();
    demo_features.insert("is_demo_user".to_string(), true);

    let modern_version = VersionMetadata {
        id: "1.21.4".into(),
        version_type: "release".into(),
        main_class: Some("net.minecraft.client.main.Main".into()),
        assets: Some("19".into()),
        asset_index: AssetIndexRef {
            id: "19".into(),
            sha1: "abc".into(),
            size: 10,
            total_size: Some(10),
            url: "https://example.invalid/19.json".into(),
        },
        downloads: VersionDownloads {
            client: DownloadArtifact {
                path: None,
                sha1: Some("def".into()),
                size: Some(16),
                url: "https://example.invalid/client.jar".into(),
            },
            server: None,
        },
        libraries: Vec::new(),
        arguments: Some(VersionArguments {
            game: vec![
                ArgumentEntry::Simple("--username".into()),
                ArgumentEntry::Simple("${auth_player_name}".into()),
                ArgumentEntry::Simple("--uuid".into()),
                ArgumentEntry::Simple("${auth_uuid}".into()),
                ArgumentEntry::Simple("--accessToken".into()),
                ArgumentEntry::Simple("${auth_access_token}".into()),
                ArgumentEntry::Conditional {
                    rules: vec![LibraryRule {
                        action: RuleAction::Allow,
                        os: None,
                        features: Some(demo_features),
                    }],
                    value: ArgumentValue::Single("--demo".into()),
                },
            ],
            jvm: vec![
                ArgumentEntry::Simple("-cp".into()),
                ArgumentEntry::Simple("${classpath}".into()),
            ],
        }),
        minecraft_arguments: None,
        java_version: None,
        logging: None,
    };

    let offline_creds = LaunchCredentials {
        username: "SteveOffline".into(),
        uuid: offline_player_uuid("SteveOffline"),
        access_token: "0".into(),
        xuid: "0".into(),
        user_type: "legacy".into(),
        is_offline: true,
    };

    let settings = EffectiveInstanceSettings::resolve(
        &LauncherConfig::default(),
        &InstanceOverrides::default(),
    );
    let platform = TargetPlatform::current();

    // Launch Offline (is_demo = false): usa username/UUID offline e NÃO injeta --demo
    let offline_plan = build_launch_plan_with_options(
        &inst,
        &modern_version,
        PathBuf::from("/usr/bin/java"),
        &offline_creds,
        &settings,
        &paths,
        &platform,
        false,
    )
    .unwrap();
    assert!(offline_plan.game_args.iter().any(|a| a == "SteveOffline"));
    assert!(
        offline_plan
            .game_args
            .iter()
            .any(|a| a == &offline_creds.uuid)
    );
    assert!(!offline_plan.game_args.iter().any(|a| a == "--demo"));

    // Launch Demo (is_demo = true): ativa regra is_demo_user e injeta --demo
    let demo_plan = build_launch_plan_with_options(
        &inst,
        &modern_version,
        PathBuf::from("/usr/bin/java"),
        &offline_creds,
        &settings,
        &paths,
        &platform,
        true,
    )
    .unwrap();
    assert!(
        demo_plan.game_args.iter().any(|a| a == "--demo"),
        "Modern demo launch must include --demo"
    );

    // Versão 1.12.2 usando minecraftArguments (sem rules/features): também deve injetar --demo
    let mut legacy_cli_version = modern_version;
    legacy_cli_version.id = "1.12.2".into();
    legacy_cli_version.arguments = None;
    legacy_cli_version.minecraft_arguments =
        Some("--username ${auth_player_name} --version ${version_name}".into());
    let legacy_demo_plan = build_launch_plan_with_options(
        &inst,
        &legacy_cli_version,
        PathBuf::from("/usr/bin/java"),
        &offline_creds,
        &settings,
        &paths,
        &platform,
        true,
    )
    .unwrap();
    assert!(
        legacy_demo_plan.game_args.iter().any(|a| a == "--demo"),
        "1.6-1.12.2 demo launch must also include --demo"
    );
}

#[test]
fn console_fonts_status_bar_tooltips_and_launch_offline_ui_are_wired() {
    for font_path in [
        "resources/fonts/jetbrains-mono/JetBrainsMono-Regular.ttf",
        "resources/fonts/fira-code/FiraCode-Regular.ttf",
        "resources/fonts/ibm-plex-mono/IBMPlexMono-Regular.ttf",
        "resources/fonts/source-code-pro/SourceCodePro-Regular.ttf",
    ] {
        assert!(Path::new(font_path).is_file(), "Missing font: {font_path}");
    }

    let theme_slint = std::fs::read_to_string("ui/theme.slint").unwrap();
    assert!(theme_slint.contains("FiraCode-Regular.ttf"));
    assert!(theme_slint.contains("IBMPlexMono-Regular.ttf"));
    assert!(theme_slint.contains("SourceCodePro-Regular.ttf"));

    let status_bar = std::fs::read_to_string("ui/components/status-bar.slint").unwrap();
    assert!(status_bar.contains("Theme.icon-check"));
    assert!(status_bar.contains("Theme.icon-x"));
    assert!(status_bar.contains("Theme.icon-download"));
    assert!(!status_bar.contains("crab-logo.svg"));

    let button_slint = std::fs::read_to_string("ui/components/button.slint").unwrap();
    assert!(button_slint.contains("interval: 1000ms;"));
    assert!(button_slint.contains("in property <string> tooltip:"));
    assert!(button_slint.contains("root.tip-x + 12px"));

    let app_slint = std::fs::read_to_string("ui/app.slint").unwrap();
    assert!(app_slint.contains("Strings.app-name + \" \" + root.app-version"));
    assert!(app_slint.contains("LaunchOfflineWindow"));
    assert!(app_slint.contains("text: @tr(\"Launch Offline\");"));
    assert!(app_slint.contains("text: @tr(\"Launch Demo\");"));
    assert!(app_slint.contains("Theme.wallpaper-opacity"));
    assert!(app_slint.contains("!Theme.disable-special-effects"));

    let settings_slint = std::fs::read_to_string("ui/views/settings-window.slint").unwrap();
    assert!(settings_slint.contains("text: @tr(\"Other\");"));
    assert!(settings_slint.contains("Disable special visual effects"));
    assert!(settings_slint.contains("Theme Wallpaper Opacity (%)"));

    // Validação de clamp de wallpaper_opacity (0..=100) via migrate
    let mut cfg = LauncherConfig::default();
    cfg.appearance.disable_special_effects = true;
    cfg.appearance.wallpaper_opacity = 150;
    cfg.migrate();
    cfg.validate().unwrap();
    assert_eq!(cfg.appearance.wallpaper_opacity, 100);
    assert!(cfg.appearance.disable_special_effects);

    // Verifica redesign da janela Java Incompatible, ícone no Console, ausência de Empty group e timer Elapsed
    let java_incompat = std::fs::read_to_string("ui/views/java-incompatible-window.slint").unwrap();
    assert!(java_incompat.contains("preferred-width: 580px;"));
    assert!(java_incompat.contains("text: @tr(\"Select Java\");"));

    let console_slint = std::fs::read_to_string("ui/views/console-window.slint").unwrap();
    assert!(console_slint.contains("in property <image> instance-icon;"));
    assert!(console_slint.contains("copied-feedback"));

    assert!(!app_slint.contains("Empty group"));

    let tp_slint = std::fs::read_to_string("ui/views/task-progress-window.slint").unwrap();
    assert!(tp_slint.contains("in-out property <int> elapsed-seconds: 0;"));
    assert!(tp_slint.contains("root.elapsed-seconds += 1;"));
    assert!(!tp_slint.contains("? root.completed-count + \" / \" + root.total-count + \" completed\"\n                        : (root.elapsed-text"));

    // Verifica Screenshots Rename preservando extensão sem duplicar .png.png
    let ss_tmp = TempDir::new().unwrap();
    let ss_dir = crab_launcher::core::resources::screenshots::screenshots_dir(ss_tmp.path());
    std::fs::create_dir_all(&ss_dir).unwrap();
    std::fs::write(ss_dir.join("old.png"), b"PNGDATA").unwrap();
    let renamed = crab_launcher::core::resources::screenshots::rename_screenshot(
        ss_tmp.path(),
        "old.png",
        "renamed_shot.png",
    )
    .unwrap();
    assert_eq!(renamed.file_name().unwrap(), "renamed_shot.png");
    assert!(renamed.is_file());
    assert!(!ss_dir.join("old.png").exists());

    // Verifica que EditInstanceWindow chama o diálogo nativo de Rename Screenshot e usa CrabStatusBanner
    let edit_slint = std::fs::read_to_string("ui/views/edit-instance-window.slint").unwrap();
    assert!(
        edit_slint
            .contains("root.request-rename-screenshot-dialog(root.selected-screenshot-file);")
    );
    assert!(edit_slint.contains("CrabStatusBanner"));

    // Verifica que SettingsWindow e SelectJavaWindow exibem ícones dos provedores Java
    assert!(settings_slint.contains("provider-key: string"));
    assert!(settings_slint.contains("CrabStatusBanner"));
    let select_java_slint = std::fs::read_to_string("ui/views/select-java-window.slint").unwrap();
    assert!(select_java_slint.contains("assets/icons/java/adoptium.png"));
    assert!(select_java_slint.contains("Theme.icon-coffee"));

    // Verifica uniformização total das janelas de progresso (sem layout legado ou install-progress-bar)
    assert!(!Path::new("ui/views/install-progress-bar.slint").exists());
    assert!(!tp_slint.contains("if root.download-items.length == 0:"));
    assert!(Path::new("src/app/task_progress_ui.rs").is_file());
}
