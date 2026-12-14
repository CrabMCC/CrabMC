use crab_launcher::core::config::{
    CONFIG_SCHEMA_VERSION, InstanceGridSpacing, InstanceIconSize, InstanceSortBy, SidebarPosition,
    StatusBarPosition, ToolbarPosition,
};
use crab_launcher::core::instance::{
    InstanceMetadata, PlaytimeStats, reorder_manual_list, sort_instances_in_place,
};
use crab_launcher::core::launch::command_builder::LaunchCommand;
use crab_launcher::core::launch::supervisor::{SupervisorLaunchSpec, run_supervisor};
use crab_launcher::core::version::VersionType;
use crab_launcher::platform::paths::AppPaths;
use crab_launcher::services::instance_manager::InstanceManager;
use crab_launcher::services::storage::{load_config, save_config};
use std::collections::BTreeMap;
use std::path::PathBuf;
use tempfile::TempDir;

fn test_paths(tmp: &TempDir) -> AppPaths {
    AppPaths {
        data_dir: tmp.path().join("data"),
        config_dir: tmp.path().join("config"),
        cache_dir: tmp.path().join("cache"),
        instances_override: None,
        mods_override: None,
        icons_override: None,
        runtimes_override: None,
        skins_override: None,
        downloads_override: None,
    }
}

#[tokio::test]
async fn config_v3_migrates_custom_jvm_args_and_persists_grid_preferences() {
    let tmp = TempDir::new().unwrap();
    let paths = test_paths(&tmp);
    std::fs::create_dir_all(&paths.config_dir).unwrap();

    let v3_json = r#"{
        "schema_version": 3,
        "language": "en",
        "appearance": {
            "theme_id": "crab-dark",
            "show_mc_version": true
        },
        "minecraft": {
            "min_memory_mb": 512,
            "max_memory_mb": 4096,
            "jvm_args": "-XX:+UseG1GC -XX:MaxGCPauseMillis=30"
        }
    }"#;
    std::fs::write(paths.config_file(), v3_json).unwrap();

    let mut cfg = load_config(&paths).await;
    assert_eq!(cfg.schema_version, CONFIG_SCHEMA_VERSION);
    assert_eq!(
        cfg.minecraft.jvm_args,
        "-XX:+UseG1GC -XX:MaxGCPauseMillis=30"
    );
    assert!(!cfg.appearance.show_mc_version);

    cfg.appearance.icon_size = InstanceIconSize::Large;
    cfg.appearance.grid_spacing = InstanceGridSpacing::Spacious;
    cfg.appearance.show_modloader_badge = true;
    cfg.general.sort_by = InstanceSortBy::Manual;
    cfg.general.manual_order = vec!["id-b".into(), "id-a".into()];
    save_config(&paths, &cfg).await.unwrap();

    let reloaded = load_config(&paths).await;
    assert_eq!(reloaded.appearance.icon_size, InstanceIconSize::Large);
    assert_eq!(
        reloaded.appearance.grid_spacing,
        InstanceGridSpacing::Spacious
    );
    assert!(reloaded.appearance.show_modloader_badge);
    assert_eq!(reloaded.general.sort_by, InstanceSortBy::Manual);
    assert_eq!(reloaded.general.manual_order, vec!["id-b", "id-a"]);
}

#[test]
fn instance_sorting_and_manual_order_preservation() {
    let mut a = InstanceMetadata::new("Zeta", "1.21.4", VersionType::Release, "Zeta").unwrap();
    let mut b = InstanceMetadata::new("Alpha", "1.20.4", VersionType::Release, "Alpha").unwrap();
    let mut c = InstanceMetadata::new("Beta", "1.19.4", VersionType::Release, "Beta").unwrap();

    a.last_played = Some(chrono::Utc::now());
    b.last_played = None;
    c.last_played = Some(chrono::Utc::now() - chrono::Duration::hours(2));

    let all_ids = vec![a.id.clone(), b.id.clone(), c.id.clone()];
    let mut manual_order = Vec::new();
    reorder_manual_list(&mut manual_order, &all_ids, &c.id, &a.id);
    assert_eq!(manual_order[0], c.id);

    let mut list = vec![a.clone(), b.clone(), c.clone()];

    sort_instances_in_place(&mut list, InstanceSortBy::Name, &manual_order);
    assert_eq!(list[0].name, "Alpha");
    assert_eq!(list[1].name, "Beta");
    assert_eq!(list[2].name, "Zeta");

    sort_instances_in_place(&mut list, InstanceSortBy::LastLaunched, &manual_order);
    assert_eq!(list[0].name, "Zeta");

    // Volta para Manual Order e confirma que a ordem personalizada foi preservada
    sort_instances_in_place(&mut list, InstanceSortBy::Manual, &manual_order);
    assert_eq!(list[0].id, c.id);
}

#[tokio::test]
async fn playtime_tracking_persists_in_instance_manager_and_headless_supervisor() {
    assert_eq!(PlaytimeStats::format_duration(0), "Never played");
    assert_eq!(PlaytimeStats::format_duration(30), "< 1m");
    assert_eq!(PlaytimeStats::format_duration(900), "15m");
    assert_eq!(PlaytimeStats::format_duration(7500), "2h 5m");

    let tmp = TempDir::new().unwrap();
    let paths = test_paths(&tmp);
    let im = InstanceManager::new(paths.clone());

    let inst = im
        .create_instance("PlaytimeTest", "1.21.4", VersionType::Release)
        .await
        .unwrap();
    let updated = im.record_playtime_session(&inst.id, 120).await.unwrap();
    assert_eq!(updated.playtime.total_playtime_secs, 120);
    assert_eq!(updated.playtime.last_session_secs, 120);
    assert_eq!(updated.playtime.launch_count, 1);

    let (shell_prog, shell_args, dummy_exe) = if cfg!(windows) {
        (
            PathBuf::from("cmd"),
            vec!["/C".into(), "exit /B 0".into()],
            PathBuf::from("cmd"),
        )
    } else {
        (
            PathBuf::from("/bin/sh"),
            vec!["-c".into(), "exit 0".into()],
            PathBuf::from("/bin/true"),
        )
    };

    // Supervisor headless também contabiliza a sessão ao encerrar com GUI fechada
    let meta_path = paths.instance_metadata_file(&inst.dir_name);
    let spec = SupervisorLaunchSpec {
        instance_id: inst.id.clone(),
        instance_name: inst.name.clone(),
        command: LaunchCommand {
            program: shell_prog,
            args: shell_args,
            env: BTreeMap::new(),
            working_dir: tmp.path().to_path_buf(),
            applied_tweaks: Vec::new(),
            warnings: Vec::new(),
            windows_high_performance_mode: false,
            windows_process_priority: Default::default(),
            windows_use_discrete_gpu: false,
        },
        log_file_path: tmp.path().join("sup.log"),
        sensitive_values: Vec::new(),
        reopen_on_exit: false,
        reopen_on_crash: false,
        reopen_on_kill: false,
        launcher_executable: dummy_exe,
        reopen_lock_dir: tmp.path().join("lock"),
        instance_metadata_path: Some(meta_path),
    };
    run_supervisor(&spec, false).await.unwrap();

    let reloaded = im.find_by_id(&inst.id).await.unwrap();
    assert_eq!(reloaded.playtime.launch_count, 2);
}

#[tokio::test]
async fn custom_icon_rename_usage_count_and_delete_preserves_original_and_reverts_instances() {
    let tmp = TempDir::new().unwrap();
    let paths = test_paths(&tmp);
    let im = InstanceManager::new(paths.clone());

    let inst1 = im
        .create_instance("IconA", "1.21.4", VersionType::Release)
        .await
        .unwrap();
    let inst2 = im
        .create_instance("IconB", "1.21.4", VersionType::Release)
        .await
        .unwrap();

    // Arquivo externo simulado pelo usuário
    let external_png = tmp.path().join("my-creeper.png");
    image::RgbaImage::from_pixel(1, 1, image::Rgba([0, 200, 255, 255]))
        .save(&external_png)
        .unwrap();

    let updated1 = im
        .import_instance_icon(&inst1.id, &external_png)
        .await
        .unwrap();
    let key = updated1.icon_key.clone().expect("imported icon key");
    im.set_instance_icon_key(&inst2.id, Some(key.clone()))
        .await
        .unwrap();

    // Nome inicial legível derivado do nome do arquivo original (não UUID)
    let listed = im.list_managed_icons_with_names();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].0, key);
    assert_eq!(listed[0].1, "my-creeper");

    // Renomeia mantendo identificador interno estável
    im.rename_managed_icon(&key, "Creeper Face").unwrap();
    let listed_after = im.list_managed_icons_with_names();
    assert_eq!(listed_after[0].0, key);
    assert_eq!(listed_after[0].1, "Creeper Face");

    // Conta uso pelas 2 instâncias e exclui
    assert_eq!(im.count_instances_using_icon(&key).await.unwrap(), 2);
    let reverted = im.delete_managed_icon(&key).await.unwrap();
    assert_eq!(reverted, 2);

    // Ambas as instâncias voltaram ao ícone padrão, arquivo gerenciado foi removido e arquivo externo preservado
    assert!(im.find_by_id(&inst1.id).await.unwrap().icon_key.is_none());
    assert!(im.find_by_id(&inst2.id).await.unwrap().icon_key.is_none());
    assert!(!paths.icons_dir().join(&key).exists());
    assert!(external_png.exists());
}

#[tokio::test]
async fn layout_customization_persists_migrates_and_resets_independently_of_theme() {
    let tmp = TempDir::new().unwrap();
    let paths = test_paths(&tmp);
    std::fs::create_dir_all(&paths.config_dir).unwrap();

    // Config anterior sem bloco `layout` migra transparentemente para padrões (Top/Right/Bottom)
    let legacy_cfg = r#"{
        "schema_version": 4,
        "appearance": { "theme_id": "nord" }
    }"#;
    std::fs::write(paths.config_file(), legacy_cfg).unwrap();

    let mut cfg = load_config(&paths).await;
    assert_eq!(cfg.layout.toolbar_position, ToolbarPosition::Top);
    assert_eq!(cfg.layout.sidebar_position, SidebarPosition::Right);
    assert_eq!(cfg.layout.status_bar_position, StatusBarPosition::Bottom);

    // Persiste layout personalizado
    cfg.layout.toolbar_position = ToolbarPosition::Bottom;
    cfg.layout.sidebar_position = SidebarPosition::Left;
    cfg.layout.status_bar_position = StatusBarPosition::Top;
    save_config(&paths, &cfg).await.unwrap();

    let mut reloaded = load_config(&paths).await;
    assert_eq!(reloaded.layout.toolbar_position, ToolbarPosition::Bottom);
    assert_eq!(reloaded.layout.sidebar_position, SidebarPosition::Left);
    assert_eq!(reloaded.layout.status_bar_position, StatusBarPosition::Top);

    // Trocar tema não altera o layout personalizado
    reloaded.appearance.theme_id = "crab-light".into();
    save_config(&paths, &reloaded).await.unwrap();
    let after_theme = load_config(&paths).await;
    assert_eq!(after_theme.layout.toolbar_position, ToolbarPosition::Bottom);
    assert_eq!(after_theme.layout.sidebar_position, SidebarPosition::Left);
    assert_eq!(
        after_theme.layout.status_bar_position,
        StatusBarPosition::Top
    );

    // Reset Layout restaura padrões sem alterar tema
    let mut reset = after_theme;
    reset.layout.reset_defaults();
    assert_eq!(reset.layout.toolbar_position, ToolbarPosition::Top);
    assert_eq!(reset.layout.sidebar_position, SidebarPosition::Right);
    assert_eq!(reset.layout.status_bar_position, StatusBarPosition::Bottom);
    assert_eq!(reset.appearance.theme_id, "crab-light");
}
