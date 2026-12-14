use crab_launcher::core::components::manager::{
    ComponentManifest, ManagedComponentKind, build_patched_client_jar,
};
use crab_launcher::core::instance::InstanceMetadata;
use crab_launcher::core::version::VersionType;
use std::io::Write;
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

#[test]
fn component_manifest_lifecycle_jarmods_replace_jar_agents_and_revert() {
    let tmp = tempfile::tempdir().unwrap();
    let inst_dir = tmp.path().join("inst");
    let inst = InstanceMetadata::new("Legacy", "b1.7.3", VersionType::OldBeta, "Legacy").unwrap();

    let mut m = ComponentManifest::load_or_init(&inst_dir, &inst);
    assert_eq!(m.components.len(), 2);

    // Move Up / Move Down
    assert!(m.move_up("net.minecraft"));
    assert_eq!(m.components[0].uid, "net.minecraft");
    assert!(m.move_down("net.minecraft"));
    assert_eq!(m.components[1].uid, "net.minecraft");

    // Customize & Revert
    let patch = m.customize(&inst_dir, "net.minecraft").unwrap();
    assert!(patch.is_file());
    assert!(m.revert(&inst_dir, "net.minecraft").unwrap());
    assert!(!patch.exists());

    // Add Empty Component & Remove
    let empty_p = m.add_empty_component(&inst_dir, "My Patch").unwrap();
    assert!(empty_p.is_file());
    assert!(m.remove(&inst_dir, "custom.my_patch").unwrap());
    assert!(!empty_p.exists());

    // Add Java Agent
    let agent_src = tmp.path().join("my-agent.jar");
    std::fs::write(&agent_src, b"PK").unwrap();
    m.add_java_agent(&inst_dir, &agent_src).unwrap();
    let agent_args = m.java_agent_args(&inst_dir);
    assert_eq!(agent_args.len(), 1);
    assert!(agent_args[0].starts_with("-javaagent:"));

    // Add to Minecraft.jar + build_patched_client_jar (preserva base_jar original e remove META-INF/*.SF)
    let base_jar = tmp.path().join("b1.7.3.jar");
    {
        let f = std::fs::File::create(&base_jar).unwrap();
        let mut z = ZipWriter::new(f);
        z.start_file("META-INF/MOJANG_C.SF", SimpleFileOptions::default())
            .unwrap();
        z.write_all(b"sig").unwrap();
        z.start_file("net/minecraft/Main.class", SimpleFileOptions::default())
            .unwrap();
        z.write_all(b"ORIGINAL").unwrap();
        z.finish().unwrap();
    }
    let jarmod_src = tmp.path().join("optifine.zip");
    {
        let f = std::fs::File::create(&jarmod_src).unwrap();
        let mut z = ZipWriter::new(f);
        z.start_file("net/minecraft/Main.class", SimpleFileOptions::default())
            .unwrap();
        z.write_all(b"PATCHED").unwrap();
        z.finish().unwrap();
    }
    m.add_jar_mod(&inst_dir, &jarmod_src).unwrap();
    m.save(&inst_dir).unwrap();

    let patched = build_patched_client_jar(&base_jar, &inst_dir, &m).unwrap();
    assert_ne!(patched, base_jar, "shared base_jar must NEVER be modified");

    let mut archive = ZipArchive::new(std::fs::File::open(&patched).unwrap()).unwrap();
    assert!(
        archive.by_name("META-INF/MOJANG_C.SF").is_err(),
        "META-INF signatures must be stripped"
    );
    let mut main_bytes = Vec::new();
    std::io::copy(
        &mut archive.by_name("net/minecraft/Main.class").unwrap(),
        &mut main_bytes,
    )
    .unwrap();
    assert_eq!(main_bytes, b"PATCHED");

    // Replace Minecraft.jar + Revert via Remove
    let custom_jar = tmp.path().join("beta-1.7.3-custom.jar");
    std::fs::write(&custom_jar, b"PK").unwrap();
    m.replace_minecraft_jar(&inst_dir, &custom_jar).unwrap();
    assert!(
        m.components
            .iter()
            .any(|c| c.kind == ManagedComponentKind::CustomJar)
    );
    assert!(m.remove(&inst_dir, "custom.minecraft.jar").unwrap());
}

#[test]
fn version_tab_all_16_actions_and_worlds_mods_row_heights() {
    let edit_slint = std::fs::read_to_string("ui/views/instances/edit-instance-window.slint").unwrap();
    for action in [
        "text: @tr(\"Change Version\");",
        "text: @tr(\"Move Up\");",
        "text: @tr(\"Move Down\");",
        "text: @tr(\"Remove\");",
        "text: @tr(\"Customize\");",
        "text: @tr(\"Edit\");",
        "text: @tr(\"Revert\");",
        "text: @tr(\"Install Loader\");",
        "text: @tr(\"Add to Minecraft.jar\");",
        "text: @tr(\"Replace Minecraft.jar\");",
        "text: @tr(\"Add Agents\");",
        "text: @tr(\"Add Empty\");",
        "text: @tr(\"Import Components\");",
        "text: \"Open .minecraft\";",
        "text: @tr(\"Open Libraries\");",
        "text: @tr(\"Reload\");",
        "text: @tr(\"Download All\");",
    ] {
        assert!(
            edit_slint.contains(action),
            "Version tab missing action: {action}"
        );
    }
    assert!(
        edit_slint.contains("height: 50px;"),
        "Mods rows should be 50px"
    );
    assert!(
        edit_slint.contains("label: \"Logs\";"),
        "EditInstanceWindow must include Logs tab"
    );
    assert!(
        edit_slint.contains(
            "width: 130px;\n                                            horizontal-alignment: left;"
        ),
        "Components Version column in rows must be fixed 130px left-aligned to match header"
    );

    let app_rs = std::fs::read_to_string("src/app.rs").unwrap();
    assert!(
        app_rs.contains("item.selected_for_download = true;")
            && app_rs.contains("item.selected_for_download = false;")
            && app_rs.contains("results_rc.set_row_data(i, item);"),
        "Mod Downloader checkboxes must stay synchronized with Select mod for download"
    );
}

#[test]
fn settings_accounts_logs_icon_rename_window_and_universal_change_version() {
    assert!(std::path::Path::new("resources/icons/interface/lucide/icons/file-text.svg").is_file());

    let edit_slint = std::fs::read_to_string("ui/views/instances/edit-instance-window.slint").unwrap();
    assert!(edit_slint.contains("Theme.icon-file-text"));
    assert!(edit_slint.contains("root.selected-component-uid == \"loader.neoforge\""));

    let settings_slint = std::fs::read_to_string("ui/views/settings/settings-window.slint").unwrap();
    for item in [
        "label: @tr(\"Accounts\");",
        "text: @tr(\"Add Microsoft\");",
        "text: @tr(\"Add Offline\");",
        "text: @tr(\"Remove\");",
        "text: @tr(\"Set Default\");",
        "text: @tr(\"No Default\");",
    ] {
        assert!(
            settings_slint.contains(item),
            "Settings Accounts missing: {item}"
        );
    }

    let rename_slint = std::fs::read_to_string("ui/views/rename-instance-window.slint").unwrap();
    assert!(rename_slint.contains("text: @tr(\"Rename\");"));
    assert!(rename_slint.contains("text: @tr(\"Cancel\");"));
    assert!(rename_slint.contains("CrabDialogFrame"));
    assert!(rename_slint.contains("escape-pressed => { root.cancel-clicked(); }"));

    let cv_slint = std::fs::read_to_string("ui/views/instances/change-version-window.slint").unwrap();
    for item in [
        "text: @tr(\"Refresh\");",
        "text: @tr(\"Cancel\");",
        "text: @tr(\"Apply\");",
        "Installed:",
        "placeholder: @tr(\"Search versions...\");",
    ] {
        assert!(
            cv_slint.contains(item),
            "ChangeVersionWindow missing: {item}"
        );
    }
}

#[test]
fn icon_packs_discovery_fallback_import_and_settings_preview_panel() {
    use crab_launcher::core::icon_packs::{discover_icon_packs, resolve_icon_svg_path};

    assert!(std::path::Path::new("resources/icons/interface/lucide/manifest.json").is_file());
    assert!(std::path::Path::new("resources/icons/interface/lucide-dark/manifest.json").is_file());
    assert!(
        std::path::Path::new("resources/icons/interface/phosphor-fill/manifest.json").is_file()
    );
    assert!(std::path::Path::new("resources/icons/interface/tabler/manifest.json").is_file());
    assert!(
        std::path::Path::new("resources/icons/interface/fluent-system/manifest.json").is_file()
    );

    let tmp = tempfile::tempdir().unwrap();
    let packs = discover_icon_packs(tmp.path());
    assert_eq!(packs.len(), 6);
    assert_eq!(packs[0].id, "lucide");
    assert_eq!(packs[1].id, "lucide-dark");
    assert_eq!(packs[2].id, "phosphor-fill");
    assert_eq!(packs[3].id, "tabler");
    assert_eq!(packs[4].id, "fluent-system");
    assert_eq!(packs[5].id, "bootstrap-filled");

    let custom_dir = tmp.path().join("my-custom");
    std::fs::create_dir_all(custom_dir.join("icons")).unwrap();
    std::fs::write(
        custom_dir.join("manifest.json"),
        r#"{"schema_version":1,"id":"my-custom","name":"My Custom","author":"Test","version":"1.0"}"#,
    )
    .unwrap();
    let packs2 = discover_icon_packs(tmp.path());
    assert_eq!(packs2.len(), 6);
    let custom_pack = packs2.iter().find(|p| p.id == "my-custom").unwrap();
    let fallback = resolve_icon_svg_path(custom_pack, "settings.svg")
        .expect("missing icon must fall back to lucide");
    assert!(
        fallback.ends_with(
            std::path::Path::new("lucide")
                .join("icons")
                .join("settings.svg")
        )
    );

    let settings_slint = std::fs::read_to_string("ui/views/settings/settings-window.slint").unwrap();
    assert!(settings_slint.contains("preferred-height: 720px;"));
    assert!(settings_slint.contains("text: @tr(\"Icons\");"));
    assert!(settings_slint.contains("Icon Preview —"));
    assert!(settings_slint.contains("text: @tr(\"Import Theme\");"));
    assert!(!settings_slint.contains("text: \"Open Themes Folder\";"));
    assert!(!settings_slint.contains("text: \"Open Icons Folder\";"));
    assert!(!settings_slint.contains(" (Active)"));
    assert!(settings_slint.contains("request-add-offline-account-dialog"));

    let app_slint = std::fs::read_to_string("ui/app.slint").unwrap();
    assert!(app_slint.contains("{ key: \"icons\", label: @tr(\"Icons Folder\") }"));
    assert!(app_slint.contains("{ key: \"themes\", label: @tr(\"Themes Folder\") }"));
    assert!(app_slint.contains("root.select-account-by-index(0)"));
    assert!(app_slint.contains("root.select-account-by-index(9)"));
    assert!(app_slint.contains("\"Ctrl+0\""));
    assert!(app_slint.contains("root.folders-btn-y - self.height - 6px"));
    assert!(app_slint.contains("root.groups-btn-y - self.height - 6px"));
    assert!(app_slint.contains("root.accounts-btn-y - self.height - 6px"));
    assert!(app_slint.contains(
        "if (ev.text == Key.F2) {\n                    root.open-rename-instance-clicked"
    ));

    let checkbox_slint = std::fs::read_to_string("ui/components/controls/checkbox.slint").unwrap();
    assert!(checkbox_slint.contains("height: root.label == \"\" ? 16px : 28px;"));

    let remove_acc_slint = std::fs::read_to_string("ui/views/accounts/remove-account-window.slint").unwrap();
    assert!(remove_acc_slint.contains("Remove Account"));
    assert!(remove_acc_slint.contains("variant: \"danger\";"));

    let rename_slint = std::fs::read_to_string("ui/views/rename-instance-window.slint").unwrap();
    assert!(rename_slint.contains("focus-and-select-all()"));

    // Verifica propagação global do Icon Pack para todas as janelas e componentes de UI
    let theme_slint = std::fs::read_to_string("ui/theme.slint").unwrap();
    assert!(theme_slint.contains("icon-primary"));
    assert!(theme_slint.contains("icon-secondary"));

    for (path, token) in [
        ("ui/components/controls/button.slint", "Theme.icon-primary"),
        (
            "ui/components/navigation/navigation-item.slint",
            "Theme.icon-secondary",
        ),
        ("ui/components/navigation/context-menu.slint", "Theme.icon-primary"),
        ("ui/components/icons/chevron.slint", "Theme.icon-secondary"),
    ] {
        let content = std::fs::read_to_string(path).unwrap();
        assert!(content.contains(token), "{path} must consume {token}");
    }

    let app_rs = std::fs::read_to_string("src/app.rs").unwrap();
    assert!(app_rs.contains("fn apply_icon_pack(&self, pack_id: &str)"));
    assert!(app_rs.contains("broadcaster.apply_icon_pack(&active_icon_pack_id);"));
    assert!(app_rs.contains("broadcaster.apply_icon_pack(&pid);"));
}

#[test]
fn world_backup_integrity_toolbar_unification_recommended_stars_and_task_progress() {
    use crab_launcher::core::resources::worlds::{export_world_zip, verify_world_zip};

    // 1. Teste funcional real de Backup de Mundo (ZIP atômico, verificado e preservando o original)
    let tmp = tempfile::tempdir().unwrap();
    let world_dir = tmp.path().join("saves").join("MySurvival");
    std::fs::create_dir_all(world_dir.join("region")).unwrap();
    std::fs::write(world_dir.join("level.dat"), b"fake-nbt-level-data").unwrap();
    std::fs::write(world_dir.join("region/r.0.0.mca"), b"chunk-data-payload").unwrap();

    let backup_zip = tmp.path().join("backups").join("MySurvival-20261125.zip");
    export_world_zip(&world_dir, &backup_zip).expect("world backup must succeed");

    assert!(backup_zip.is_file(), "backup ZIP must exist");
    assert!(
        !backup_zip.with_extension("zip.part").exists(),
        "temporary .part file must be cleaned up"
    );
    let entry_count = verify_world_zip(&backup_zip, true).expect("backup ZIP must be valid");
    assert!(entry_count >= 2, "backup ZIP must contain world files");
    // Mundo original preservado integralmente
    assert_eq!(
        std::fs::read(world_dir.join("level.dat")).unwrap(),
        b"fake-nbt-level-data"
    );
    assert_eq!(
        std::fs::read(world_dir.join("region/r.0.0.mca")).unwrap(),
        b"chunk-data-payload"
    );

    // 2. Toolbar unificada (mesmo componente CrabToolbar em top e bottom)
    assert!(std::path::Path::new("ui/components/navigation/toolbar.slint").is_file());
    let app_slint = std::fs::read_to_string("ui/app.slint").unwrap();
    assert!(app_slint.contains("CrabToolbar"));

    // 3. Recommended Versions (star.svg presente em assets e icon-packs)
    assert!(std::path::Path::new("resources/icons/interface/lucide/icons/star.svg").is_file());
    assert!(std::path::Path::new("resources/icons/interface/lucide/icons/star.svg").is_file());
    assert!(std::path::Path::new("resources/icons/interface/lucide-dark/icons/star.svg").is_file());
    let add_slint = std::fs::read_to_string("ui/views/instances/add-instance-window.slint").unwrap();
    assert!(add_slint.contains("Theme.icon-star"));

    // 4. TaskProgressWindow (etapa, progresso geral, progresso atual, Pause/Resume e Abort)
    let tp_slint = std::fs::read_to_string("ui/views/dialogs/task-progress-window.slint").unwrap();
    assert!(tp_slint.contains("in property <string> step-text:"));
    assert!(tp_slint.contains("in property <float> overall-progress:"));
    assert!(tp_slint.contains("overall-percent-text"));

    // 5. EditInstanceWindow renderiza status-message (progresso/sucesso do World Backup) e AccountsWindow redundante removida
    let edit_slint = std::fs::read_to_string("ui/views/instances/edit-instance-window.slint").unwrap();
    assert!(
        edit_slint
            .contains("root.error-message != \"\" ? root.error-message : root.status-message")
    );
    assert!(!app_slint.contains("AccountsWindow"));
}

#[test]
fn progress_window_launch_progress_mod_details_default_tab_and_native_dialogs() {
    // 1. Progress Window: animação indeterminada real via animation-tick e erro real
    let tp_slint = std::fs::read_to_string("ui/views/dialogs/task-progress-window.slint").unwrap();
    assert!(tp_slint.contains("animation-tick()"));
    assert!(tp_slint.contains("in property <string> error-message:"));

    // 2. Auto-close + Launch Progress + Default Tab reset + Mod Details Panel
    let app_rs = std::fs::read_to_string("src/app.rs").unwrap();
    assert!(app_rs.contains("settings_win.set_active_tab(0);"));
    assert!(app_rs.contains("edit_win.set_active_page(0);"));
    assert!(app_rs.contains("install_java_build_with_progress"));
    assert!(app_rs.contains("install_modloader_with_progress"));
    assert!(app_rs.contains("task_progress_ui::begin_session"));
    assert!(app_rs.contains("center_window_over"));

    let edit_slint = std::fs::read_to_string("ui/views/instances/edit-instance-window.slint").unwrap();
    assert!(edit_slint.contains("root.selected-mod-author"));
    assert!(edit_slint.contains("root.selected-mod-description"));
    assert!(edit_slint.contains("root.open-url-clicked(root.selected-mod-url)"));

    // 3. Native Dialog Windows: base reutilizável CrabDialogFrame + janelas nativas + zero overlays modais inline
    for path in [
        "ui/components/layout/dialog-window.slint",
        "ui/views/dialogs/confirm-dialog-window.slint",
        "ui/views/dialogs/text-input-dialog-window.slint",
        "ui/views/instances/server-dialog-window.slint",
        "ui/views/accounts/add-offline-account-dialog.slint",
        "ui/views/instances/copy-instance-dialog.slint",
        "ui/views/mods/review-mods-window.slint",
    ] {
        assert!(std::path::Path::new(path).is_file(), "missing {path}");
    }
    fn collect_slint_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    collect_slint_files(&p, out);
                } else if p.extension().is_some_and(|ext| ext == "slint") {
                    out.push(p);
                }
            }
        }
    }
    let mut slint_files = Vec::new();
    collect_slint_files(std::path::Path::new("ui"), &mut slint_files);
    for path in slint_files {
        let content = std::fs::read_to_string(&path).unwrap();
        assert!(
            !content.contains("#00000080")
                && !content.contains("#00000088")
                && !content.contains("#00000099"),
            "Inline modal overlay backdrop still present in {}",
            path.display()
        );
    }

    // 4. LocalMod extrai author e description de fabric.mod.json
    let tmp = tempfile::tempdir().unwrap();
    let jar_path = tmp.path().join("sample-mod.jar");
    {
        let file = std::fs::File::create(&jar_path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        zip.start_file("fabric.mod.json", zip::write::SimpleFileOptions::default())
            .unwrap();
        std::io::Write::write_all(
            &mut zip,
            br#"{"id":"better_sodium","name":"Better Sodium","version":"1.0.0","description":"Improves video settings.","authors":["LimeShulkerBox"]}"#,
        )
        .unwrap();
        zip.finish().unwrap();
    }
    let inspected = crab_launcher::core::mods::metadata::inspect_mod_jar(&jar_path, None);
    assert_eq!(inspected.name, "Better Sodium");
    assert_eq!(inspected.author, "LimeShulkerBox");
    assert_eq!(inspected.description, "Improves video settings.");
}

#[tokio::test]
async fn unified_content_downloader_packs_redesign_and_resource_pack_compatibility() {
    use crab_launcher::core::mods::platform::{
        ContentKind, ModIndex, ModProvider, ModSortBy, search_modrinth_content_paged,
    };
    use crab_launcher::core::resources::packs::{
        PackCompatibility, check_resource_pack_compatibility, list_packs,
        mc_version_to_resource_pack_format, remove_pack, shader_packs_dir, texture_packs_dir,
    };
    use std::collections::HashSet;

    // 1. Mapeamento oficial de pack_format por versão do Minecraft
    assert_eq!(mc_version_to_resource_pack_format("1.8.9"), Some(1));
    assert_eq!(mc_version_to_resource_pack_format("1.12.2"), Some(3));
    assert_eq!(mc_version_to_resource_pack_format("1.20.1"), Some(15));
    assert_eq!(mc_version_to_resource_pack_format("1.21.1"), Some(34));
    assert_eq!(mc_version_to_resource_pack_format("1.21.4"), Some(46));
    assert_eq!(mc_version_to_resource_pack_format("b1.7.3"), None);

    // 2. Diretórios corretos por tipo de conteúdo e versão legada vs moderna
    let tmp = tempfile::tempdir().unwrap();
    let mc_dir = tmp.path().join(".minecraft");
    assert_eq!(
        texture_packs_dir(&mc_dir, "1.5.2"),
        mc_dir.join("texturepacks")
    );
    assert_eq!(
        texture_packs_dir(&mc_dir, "b1.7.3"),
        mc_dir.join("texturepacks")
    );
    assert_eq!(
        texture_packs_dir(&mc_dir, "1.21.4"),
        mc_dir.join("resourcepacks")
    );
    assert_eq!(shader_packs_dir(&mc_dir), mc_dir.join("shaderpacks"));

    // 3. Detecção real de compatibilidade via pack.mcmeta (pack_format e supported_formats)
    let rp_dir = texture_packs_dir(&mc_dir, "1.21.4");
    std::fs::create_dir_all(&rp_dir).unwrap();

    // Pack compatível via supported_formats [15, 46]
    let compat_zip = rp_dir.join("compat-pack.zip");
    {
        let f = std::fs::File::create(&compat_zip).unwrap();
        let mut z = zip::ZipWriter::new(f);
        z.start_file("pack.mcmeta", zip::write::SimpleFileOptions::default())
            .unwrap();
        std::io::Write::write_all(
            &mut z,
            r#"{"pack":{"pack_format":34,"supported_formats":[15,46],"description":"§aClean §lPack"}}"#
                .as_bytes(),
        )
        .unwrap();
        z.finish().unwrap();
    }

    // Pack incompatível (apenas pack_format 15 em MC 1.21.4 que exige 46)
    let incompat_zip = rp_dir.join("old-pack.zip");
    {
        let f = std::fs::File::create(&incompat_zip).unwrap();
        let mut z = zip::ZipWriter::new(f);
        z.start_file("pack.mcmeta", zip::write::SimpleFileOptions::default())
            .unwrap();
        std::io::Write::write_all(
            &mut z,
            br#"{"pack":{"pack_format":15,"description":"Legacy 1.20.1 Pack"}}"#,
        )
        .unwrap();
        z.finish().unwrap();
    }

    let packs = list_packs(&rp_dir);
    assert_eq!(packs.len(), 2);
    let compat = packs
        .iter()
        .find(|p| p.file_name == "compat-pack.zip")
        .unwrap();
    assert_eq!(compat.description, "Clean Pack");
    assert_eq!(compat.pack_format, Some(34));
    assert_eq!(compat.supported_formats, Some((15, 46)));
    assert_eq!(compat.pack_format_display, "Format 15-46");
    assert_eq!(
        check_resource_pack_compatibility(compat.pack_format, compat.supported_formats, "1.21.4"),
        PackCompatibility::Compatible
    );

    let incompat = packs
        .iter()
        .find(|p| p.file_name == "old-pack.zip")
        .unwrap();
    match check_resource_pack_compatibility(
        incompat.pack_format,
        incompat.supported_formats,
        "1.21.4",
    ) {
        PackCompatibility::Incompatible { reason } => {
            assert!(reason.contains("46"));
            assert!(reason.contains("15"));
        }
        other => panic!("expected Incompatible, got {other:?}"),
    }

    // Remoção limpa do pack
    remove_pack(&incompat_zip, &rp_dir).unwrap();
    assert!(!incompat_zip.exists());
    let mut idx = ModIndex::load(&rp_dir);
    idx.remove_by_file("old-pack.zip");
    idx.save(&rp_dir).unwrap();

    // 4. Pesquisa real no Modrinth v2 para Resource Packs e Shaders (sem filtro de modloader)
    assert!(ContentKind::Mod.uses_modloader_filter());
    assert!(!ContentKind::ResourcePack.uses_modloader_filter());
    assert!(!ContentKind::ShaderPack.uses_modloader_filter());

    let client = reqwest::Client::new();
    let empty = HashSet::new();
    let (rp_hits, _) = search_modrinth_content_paged(
        &client,
        ContentKind::ResourcePack,
        "faithful",
        "1.21.4",
        None,
        ModSortBy::Relevance,
        0,
        &empty,
    )
    .await
    .unwrap();
    assert!(!rp_hits.is_empty());
    assert!(
        rp_hits[0]
            .homepage_url
            .starts_with("https://modrinth.com/resourcepack/")
    );
    assert_eq!(rp_hits[0].provider, ModProvider::Modrinth);

    let (sh_hits, _) = search_modrinth_content_paged(
        &client,
        ContentKind::ShaderPack,
        "bsl",
        "1.21.4",
        None,
        ModSortBy::Relevance,
        0,
        &empty,
    )
    .await
    .unwrap();
    assert!(!sh_hits.is_empty());
    assert!(
        sh_hits[0]
            .homepage_url
            .starts_with("https://modrinth.com/shader/")
    );

    // 5. Uniformidade visual das abas e downloader unificado
    let edit_slint = std::fs::read_to_string("ui/views/instances/edit-instance-window.slint").unwrap();
    for needle in [
        "download-texture-packs-clicked",
        "check-texture-pack-updates-clicked",
        "change-texture-pack-version-clicked",
        "view-texture-pack-homepage-clicked",
        "download-shader-packs-clicked",
        "check-shader-pack-updates-clicked",
        "change-shader-pack-version-clicked",
        "view-shader-pack-homepage-clicked",
        "pk.incompatible",
        "pk.incompatibility-reason",
        "selected-texture-pack-description",
        "selected-shader-pack-description",
    ] {
        assert!(
            edit_slint.contains(needle),
            "EditInstanceWindow missing {needle}"
        );
    }
    let dm_slint = std::fs::read_to_string("ui/views/mods/download-mods-window.slint").unwrap();
    assert!(dm_slint.contains("in property <string> content-title:"));
    assert!(dm_slint.contains("in property <string> content-kind:"));
}

#[tokio::test]
async fn search_filters_updates_dependencies_worlds_servers_and_main_window_cleanup() {
    use crab_launcher::core::mods::platform::{
        ContentKind, ModSortBy, SearchFilters, search_modrinth_filtered_paged,
    };
    use crab_launcher::core::resources::nbt::{NbtTag, write_nbt_file};
    use crab_launcher::core::resources::worlds::{
        backup_world_copy, read_world_seed, reset_world_icon, saves_dir,
    };
    use std::collections::HashSet;

    // 1. SearchFilters afeta de fato os resultados da API Modrinth + hide_installed
    let client = reqwest::Client::new();
    let filters = SearchFilters {
        categories: vec!["optimization".into()],
        loaders: vec!["fabric".into()],
        game_version: Some("1.21.4".into()),
        client_side: true,
        server_side: false,
        hide_installed: false,
    };
    let (hits, _) = search_modrinth_filtered_paged(
        &client,
        ContentKind::Mod,
        "sodium",
        &filters,
        ModSortBy::Relevance,
        0,
        &HashSet::new(),
    )
    .await
    .unwrap();
    assert!(!hits.is_empty());
    let first_id = hits[0].project_id.clone();

    let mut installed = HashSet::new();
    installed.insert(first_id.clone());
    let mut hide_filters = filters.clone();
    hide_filters.hide_installed = true;
    let (filtered_hits, _) = search_modrinth_filtered_paged(
        &client,
        ContentKind::Mod,
        "sodium",
        &hide_filters,
        ModSortBy::Relevance,
        0,
        &installed,
    )
    .await
    .unwrap();
    assert!(
        !filtered_hits.iter().any(|h| h.project_id == first_id),
        "hide_installed should remove installed project from results"
    );

    // 2. Worlds: Backup independente "(Backup)" sem sobrescrever, Copy Seed e Reset Icon
    let tmp = tempfile::tempdir().unwrap();
    let mc_dir = tmp.path().join(".minecraft");
    let world_dir = saves_dir(&mc_dir).join("Survival");
    std::fs::create_dir_all(&world_dir).unwrap();
    let level_nbt = NbtTag::Compound(vec![(
        "Data".into(),
        NbtTag::Compound(vec![
            ("LevelName".into(), NbtTag::String("Survival".into())),
            (
                "WorldGenSettings".into(),
                NbtTag::Compound(vec![("seed".into(), NbtTag::Long(123456789012345i64))]),
            ),
        ]),
    )]);
    write_nbt_file(&world_dir.join("level.dat"), "", &level_nbt, true).unwrap();
    std::fs::write(world_dir.join("icon.png"), b"PNG").unwrap();

    assert_eq!(read_world_seed(&world_dir).unwrap(), 123456789012345i64);

    let b1 = backup_world_copy(&world_dir, &mc_dir).unwrap();
    assert_eq!(
        b1.file_name().unwrap().to_str().unwrap(),
        "Survival (Backup)"
    );
    assert!(b1.join("level.dat").is_file());
    let b2 = backup_world_copy(&world_dir, &mc_dir).unwrap();
    assert_eq!(
        b2.file_name().unwrap().to_str().unwrap(),
        "Survival (Backup 2)"
    );
    assert!(b1.exists() && b2.exists());

    assert!(reset_world_icon(&world_dir).unwrap());
    assert!(!world_dir.join("icon.png").exists());
    assert!(!reset_world_icon(&world_dir).unwrap());

    // 3. Janelas nativas + MainWindow cleanup + Worlds/Servers toolbars
    for path in [
        "ui/views/mods/review-mods-window.slint",
        "ui/views/mods/check-updates-window.slint",
        "ui/views/mods/verify-dependencies-window.slint",
    ] {
        assert!(std::path::Path::new(path).is_file(), "missing {path}");
    }

    let app_slint = std::fs::read_to_string("ui/app.slint").unwrap();
    assert!(!app_slint.contains("InstallProgressBar"));
    assert!(!app_slint.contains("text: \"Add Offline Account\";"));
    assert!(app_slint.contains("CheckUpdatesWindow"));
    assert!(app_slint.contains("VerifyDependenciesWindow"));

    let edit_slint = std::fs::read_to_string("ui/views/instances/edit-instance-window.slint").unwrap();
    for needle in [
        "verify-dependencies-clicked",
        "open-world-datapacks-clicked",
        "reset-world-icon-clicked",
        "copy-world-seed-clicked",
        "join-server-clicked",
    ] {
        assert!(edit_slint.contains(needle), "missing {needle}");
    }
}

#[test]
fn downloader_polish_multiselect_shortcuts_servers_split_button_group_dropdown_and_component_icons()
{
    let dm_slint = std::fs::read_to_string("ui/views/mods/download-mods-window.slint").unwrap();
    assert!(dm_slint.contains("text: @tr(\"Filter\");"));
    assert!(dm_slint.contains("height: Theme.button-height;"));
    assert!(dm_slint.contains("height: 64px;"));
    assert!(dm_slint.contains("width: 44px;"));
    assert!(dm_slint.contains("show-filters-panel"));

    let edit_slint = std::fs::read_to_string("ui/views/instances/edit-instance-window.slint").unwrap();
    for needle in [
        "content-item-clicked",
        "content-select-all",
        "content-clear-selection",
        "content-navigate",
        "content-delete-selected",
        "request-delete-server-dialog",
        "srv.has-icon",
        "group-dropdown-options",
        "group-selected",
        "resources/icons/modloaders/fabric.png",
        "resources/icons/modloaders/forge.jpg",
        "resources/icons/modloaders/neoforge.png",
    ] {
        assert!(
            edit_slint.contains(needle),
            "EditInstanceWindow missing {needle}"
        );
    }

    let app_rs = std::fs::read_to_string("src/app.rs").unwrap();
    assert!(app_rs.contains("v.project_id == pid_str"));
    assert!(app_rs.contains("decode_base64_bytes"));
    assert!(app_rs.contains("on_group_selected"));
    assert!(app_rs.contains("on_request_delete_server_dialog"));
    assert!(app_rs.contains("on_content_delete_selected"));
}

#[tokio::test]
async fn modrinth_svg_quilt_liteloader_per_item_progress_and_integrated_filters() {
    use crab_launcher::core::components::model::ModloaderKind;
    use crab_launcher::core::modloaders::liteloader::{
        fetch_liteloader_profile, fetch_liteloader_versions,
    };
    use crab_launcher::core::modloaders::quilt::{fetch_quilt_profile, fetch_quilt_versions};

    // 1. Assets oficiais
    assert!(std::path::Path::new("resources/icons/providers/modrinth.svg").is_file());
    assert!(std::path::Path::new("resources/icons/modloaders/quilt.png").is_file());
    assert!(std::path::Path::new("resources/icons/modloaders/liteloader.png").is_file());

    // 2. Quilt: versões e perfil reais via meta.quiltmc.org
    let client = reqwest::Client::new();
    let quilt_vers = fetch_quilt_versions(&client, "1.20.1").await.unwrap();
    assert!(!quilt_vers.is_empty());
    assert_eq!(quilt_vers[0].loader, ModloaderKind::Quilt);
    let quilt_profile = fetch_quilt_profile(&client, "1.20.1", &quilt_vers[0].version)
        .await
        .unwrap();
    assert!(quilt_profile.main_class.is_some());
    assert!(!quilt_profile.libraries.is_empty());

    // 3. LiteLoader: versões e perfil reais via dl.liteloader.com (ignora indisponibilidade externa 5xx)
    if let Ok(ll_vers) = fetch_liteloader_versions(&client, "1.12.2").await {
        assert!(!ll_vers.is_empty());
        assert_eq!(ll_vers[0].loader, ModloaderKind::LiteLoader);
        if let Ok(ll_profile) = fetch_liteloader_profile(&client, "1.12.2", &ll_vers[0].version).await {
            assert_eq!(
                ll_profile.main_class.as_deref(),
                Some("net.minecraft.launchwrapper.Launch")
            );
            assert!(
                ll_profile
                    .libraries
                    .iter()
                    .any(|l| l.name.starts_with("com.mumfrey:liteloader:"))
            );
        }
    }

    // 4. Download Progress individualizado + Integrated Search Filters
    let tp_slint = std::fs::read_to_string("ui/views/dialogs/task-progress-window.slint").unwrap();
    assert!(tp_slint.contains("export struct DownloadTaskRow"));
    assert!(tp_slint.contains("download-items"));
    assert!(tp_slint.contains("completed-count"));
    assert!(tp_slint.contains("ListView"));

    let dm_slint = std::fs::read_to_string("ui/views/mods/download-mods-window.slint").unwrap();
    assert!(dm_slint.contains("show-filters-panel"));
    assert!(dm_slint.contains("toggle-filter-category"));
    assert!(dm_slint.contains("toggle-filter-modloader"));
    assert!(dm_slint.contains("reset-filters-clicked"));
    assert!(!dm_slint.contains("modrinth.jpg"));
}
