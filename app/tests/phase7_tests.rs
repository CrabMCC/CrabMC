use crab_launcher::core::resources::nbt::{NbtTag, read_nbt_file, write_nbt_file};
use crab_launcher::core::resources::packs::{
    has_known_shader_mod, import_pack, list_packs, shader_packs_dir, texture_packs_dir,
};
use crab_launcher::core::resources::servers::{MinecraftServerEntry, load_servers, save_servers};
use crab_launcher::core::resources::worlds::{
    delete_world, export_world_zip, import_world_zip, list_worlds, rename_world,
};
use std::io::Write;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

#[test]
fn vice_theme_font_wallpaper_and_instant_apply_regressions() {
    assert!(
        std::path::Path::new("resources/themes/vice/fonts/pricedown.otf").is_file(),
        "Pricedown font must be bundled under assets/themes/vice/fonts/"
    );
    assert!(
        std::path::Path::new("resources/themes/vice/wallpaper.png").is_file(),
        "Vice wallpaper must be moved to assets/themes/vice/wallpaper.png"
    );
    assert!(
        !std::path::Path::new("tests/vice.png").exists(),
        "tests/vice.png must not remain in tests/"
    );

    let theme_slint = std::fs::read_to_string("ui/theme.slint").unwrap();
    assert!(
        theme_slint.contains("resources/themes/vice/fonts/pricedown.otf"),
        "ui/theme.slint must import pricedown.otf"
    );

    let app_slint = std::fs::read_to_string("ui/app.slint").unwrap();
    assert!(
        app_slint.contains("Theme.enable-theme-wallpapers")
            && app_slint.contains("Theme.is-vice-theme"),
        "MainWindow must wire Vice theme and wallpaper visibility"
    );

    let settings_slint =
        std::fs::read_to_string("ui/views/settings/settings-window.slint").unwrap();
    assert!(
        settings_slint.contains("root.grid-icon-size = id == \"0\" ? 0 : id == \"2\" ? 2 : 1;"),
        "Selecting Icon Size must update grid-icon-size immediately"
    );
}

#[test]
fn texture_and_shader_packs_version_detection_import_and_conflict_check() {
    let tmp = tempfile::tempdir().unwrap();
    let mc_dir = tmp.path().join(".minecraft");

    assert!(texture_packs_dir(&mc_dir, "1.5.2").ends_with("texturepacks"));
    assert!(texture_packs_dir(&mc_dir, "1.21.4").ends_with("resourcepacks"));
    assert!(shader_packs_dir(&mc_dir).ends_with("shaderpacks"));

    // Cria ZIP válido de resource pack com pack.mcmeta
    let src_zip = tmp.path().join("faithful.zip");
    {
        let f = std::fs::File::create(&src_zip).unwrap();
        let mut zip = ZipWriter::new(f);
        zip.start_file("pack.mcmeta", SimpleFileOptions::default())
            .unwrap();
        zip.write_all(br#"{"pack":{"pack_format":34,"description":"Crisp 32x textures"}}"#)
            .unwrap();
        zip.finish().unwrap();
    }

    let rp_dir = texture_packs_dir(&mc_dir, "1.21.4");
    import_pack(&src_zip, &rp_dir).expect("import must succeed");
    assert!(
        import_pack(&src_zip, &rp_dir).is_err(),
        "duplicate import must not silently overwrite"
    );

    let packs = list_packs(&rp_dir);
    assert_eq!(packs.len(), 1);
    assert_eq!(packs[0].display_name, "faithful");
    assert_eq!(packs[0].description, "Crisp 32x textures");

    // Detecção de mod de shaders
    assert!(!has_known_shader_mod(&mc_dir));
    std::fs::create_dir_all(mc_dir.join("mods")).unwrap();
    std::fs::write(mc_dir.join("mods").join("iris-mc1.21.4.jar"), b"PK").unwrap();
    assert!(has_known_shader_mod(&mc_dir));
}

#[test]
fn worlds_nbt_read_rename_export_import_and_running_guard() {
    let tmp = tempfile::tempdir().unwrap();
    let mc_dir = tmp.path().join(".minecraft");
    let world_dir = mc_dir.join("saves").join("SurvivalWorld");
    std::fs::create_dir_all(&world_dir).unwrap();

    let root = NbtTag::Compound(vec![(
        "Data".into(),
        NbtTag::Compound(vec![
            ("LevelName".into(), NbtTag::String("My Survival".into())),
            ("GameType".into(), NbtTag::Int(0)),
            ("LastPlayed".into(), NbtTag::Long(1_700_000_000_000)),
            (
                "Version".into(),
                NbtTag::Compound(vec![("Name".into(), NbtTag::String("1.21.4".into()))]),
            ),
        ]),
    )]);
    write_nbt_file(&world_dir.join("level.dat"), "", &root, true).unwrap();

    let worlds = list_worlds(&mc_dir);
    assert_eq!(worlds.len(), 1);
    assert_eq!(worlds[0].display_name, "My Survival");
    assert_eq!(worlds[0].mc_version, "1.21.4");
    assert_eq!(worlds[0].game_mode, "Survival");

    // Bloqueia rename/delete enquanto instância está rodando
    assert!(rename_world(&world_dir, "Blocked", true).is_err());
    assert!(delete_world(&world_dir, &mc_dir, true).is_err());

    // Renomeia com instância parada
    rename_world(&world_dir, "Renamed World", false).unwrap();
    assert_eq!(list_worlds(&mc_dir)[0].display_name, "Renamed World");

    // Exporta e importa como novo mundo
    let backup_zip = tmp.path().join("BackupWorld.zip");
    export_world_zip(&world_dir, &backup_zip).unwrap();
    let imported = import_world_zip(&backup_zip, &mc_dir).unwrap();
    assert!(imported.join("level.dat").is_file());
    assert_eq!(list_worlds(&mc_dir).len(), 2);
}

#[test]
fn servers_dat_nbt_roundtrip_preserves_unknown_fields() {
    let tmp = tempfile::tempdir().unwrap();
    let mc_dir = tmp.path().join(".minecraft");
    std::fs::create_dir_all(&mc_dir).unwrap();

    // Cria servers.dat inicial com campo extra desconhecido
    let initial = NbtTag::Compound(vec![(
        "servers".into(),
        NbtTag::List(
            10,
            vec![NbtTag::Compound(vec![
                ("name".into(), NbtTag::String("Hypixel".into())),
                ("ip".into(), NbtTag::String("mc.hypixel.net".into())),
                ("acceptTextures".into(), NbtTag::Byte(1)),
            ])],
        ),
    )]);
    write_nbt_file(&mc_dir.join("servers.dat"), "", &initial, false).unwrap();

    let mut servers = load_servers(&mc_dir).unwrap();
    assert_eq!(servers.len(), 1);
    assert_eq!(servers[0].name, "Hypixel");

    servers.push(MinecraftServerEntry::new("Local", "127.0.0.1:25565"));
    assert!(save_servers(&mc_dir, &servers, true).is_err());
    save_servers(&mc_dir, &servers, false).unwrap();

    let reloaded = load_servers(&mc_dir).unwrap();
    assert_eq!(reloaded.len(), 2);
    assert_eq!(reloaded[1].ip, "127.0.0.1:25565");

    // Verifica que o campo desconhecido acceptTextures foi preservado
    let (_, raw_nbt) = read_nbt_file(&mc_dir.join("servers.dat")).unwrap();
    let Some(NbtTag::List(_, list)) = raw_nbt.get("servers") else {
        panic!("expected servers list");
    };
    assert_eq!(list[0].get("acceptTextures"), Some(&NbtTag::Byte(1)));
}

#[test]
fn vice_real_background_blur_and_edit_instance_tabs_wiring() {
    assert!(
        std::path::Path::new("resources/themes/vice/wallpaper-blurred.png").is_file(),
        "Pre-blurred Vice wallpaper asset must exist"
    );

    let toolbar_slint = std::fs::read_to_string("ui/components/navigation/toolbar.slint").unwrap();
    let status_bar_slint =
        std::fs::read_to_string("ui/components/layout/status-bar.slint").unwrap();
    assert!(
        toolbar_slint.contains("resources/themes/vice/wallpaper-blurred.png")
            && status_bar_slint.contains("resources/themes/vice/wallpaper-blurred.png"),
        "Toolbar and Status Bar must use wallpaper-blurred.png for real Vice backdrop blur"
    );

    let sidebar_slint = std::fs::read_to_string("ui/components/navigation/sidebar.slint").unwrap();
    assert!(
        sidebar_slint.contains("resources/themes/vice/wallpaper-blurred.png"),
        "Instance Sidebar must use wallpaper-blurred.png for real Vice backdrop blur"
    );

    let edit_slint =
        std::fs::read_to_string("ui/views/instances/edit-instance-window.slint").unwrap();
    for expected in [
        "label: @tr(\"Version\");",
        "label: \"Mods\";",
        "label: @tr(\"Texture Packs\");",
        "label: @tr(\"Shader Packs\");",
        "label: @tr(\"Worlds\");",
        "label: @tr(\"Servers\");",
        "label: @tr(\"Settings\");",
    ] {
        assert!(
            edit_slint.contains(expected),
            "EditInstanceWindow missing expected element: {expected}"
        );
    }
}
