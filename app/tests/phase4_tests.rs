use crab_launcher::core::auth::account::LaunchCredentials;
use crab_launcher::core::config::{
    CONFIG_SCHEMA_VERSION, LaunchBehavior, LauncherConfig, detect_conflicting_jvm_args,
    strip_conflicting_memory_args, validate_memory_for_java_arch,
};
use crab_launcher::core::instance::{
    EffectiveInstanceSettings, InstanceMetadata, InstanceOverrides, SettingSource,
};
use crab_launcher::core::launch::command_builder::build_launch_command;
use crab_launcher::core::launch::planner::{
    build_launch_plan, build_launch_summary, ensure_legacy_fullscreen_option,
    verify_required_files_incremental,
};
use crab_launcher::core::launch::supervisor::{
    ProcessExitKind, SupervisorLaunchSpec, run_supervisor,
};
use crab_launcher::core::minecraft::libraries::TargetPlatform;
use crab_launcher::core::minecraft::metadata::{
    ArgumentEntry, ArgumentValue, AssetIndexRef, DownloadArtifact, JavaVersionRequirement, Library,
    LibraryRule, RuleAction, VersionArguments, VersionDownloads, VersionMetadata,
};
use crab_launcher::core::tweaks::model::{
    GpuDetectionReport, GpuDevice, GpuOffloadMethod, GpuVendor, PerformanceTweaks,
    SystemCapabilities, ToolAvailability,
};
use crab_launcher::core::tweaks::resolver::resolve_performance_tweaks;
use crab_launcher::core::version::VersionType;
use crab_launcher::platform::paths::AppPaths;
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

fn sample_modern_version() -> VersionMetadata {
    VersionMetadata {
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
        java_version: Some(JavaVersionRequirement {
            component: Some("java-runtime-delta".into()),
            major_version: 21,
        }),
        libraries: Vec::new(),
        logging: None,
        arguments: Some(VersionArguments {
            jvm: vec![
                ArgumentEntry::Simple("-Djava.library.path=${natives_directory}".into()),
                ArgumentEntry::Simple("-cp".into()),
                ArgumentEntry::Simple("${classpath}".into()),
            ],
            game: vec![
                ArgumentEntry::Simple("--username".into()),
                ArgumentEntry::Simple("${auth_player_name}".into()),
                ArgumentEntry::Simple("--version".into()),
                ArgumentEntry::Simple("${version_name}".into()),
                ArgumentEntry::Simple("--accessToken".into()),
                ArgumentEntry::Simple("${auth_access_token}".into()),
                ArgumentEntry::Conditional {
                    rules: vec![LibraryRule {
                        action: RuleAction::Allow,
                        os: None,
                        features: Some(
                            [("has_custom_resolution".to_string(), true)]
                                .into_iter()
                                .collect(),
                        ),
                    }],
                    value: ArgumentValue::Multiple(vec![
                        "--width".into(),
                        "${resolution_width}".into(),
                        "--height".into(),
                        "${resolution_height}".into(),
                    ]),
                },
            ],
        }),
        minecraft_arguments: None,
    }
}

fn sample_legacy_pre16_version() -> VersionMetadata {
    VersionMetadata {
        id: "1.5.2".into(),
        version_type: "release".into(),
        main_class: Some("net.minecraft.launchwrapper.Launch".into()),
        assets: Some("legacy".into()),
        asset_index: AssetIndexRef {
            id: "legacy".into(),
            sha1: "abc".into(),
            size: 10,
            total_size: Some(10),
            url: "https://example.invalid/legacy.json".into(),
        },
        downloads: VersionDownloads {
            client: DownloadArtifact {
                path: None,
                sha1: Some("def".into()),
                size: Some(16),
                url: "https://example.invalid/1.5.2.jar".into(),
            },
            server: None,
        },
        java_version: None,
        libraries: vec![Library {
            name: "org.lwjgl.lwjgl:lwjgl:2.9.0".into(),
            downloads: None,
            url: None,
            rules: Vec::new(),
            natives: None,
            extract: None,
        }],
        logging: None,
        arguments: None,
        minecraft_arguments: Some("${auth_player_name} ${auth_session} --gameDir ${game_directory} --assetsDir ${game_assets}".into()),
    }
}

fn sample_caps(
    gamemode: ToolAvailability,
    mangohud: ToolAvailability,
    gpu: GpuDetectionReport,
    zink: ToolAvailability,
) -> SystemCapabilities {
    SystemCapabilities {
        os_name: "Linux Test".into(),
        cpu_arch: "x86_64".into(),
        display_session: "Wayland".into(),
        gamemode,
        gamemode_executable: Some(PathBuf::from("/usr/bin/gamemoderun")),
        mangohud,
        mangohud_executable: Some(PathBuf::from("/usr/bin/mangohud")),
        mangohud_config_path: None,
        vulkan_available: zink.is_available(),
        vulkan_detail: "Test Vulkan".into(),
        zink,
        gpu,
    }
}

#[test]
fn effective_settings_inherit_global_and_apply_independent_overrides() {
    let mut global = LauncherConfig::default();
    global.minecraft.window_width = 1600;
    global.minecraft.window_height = 900;
    global.minecraft.start_fullscreen = false;
    global.minecraft.on_launch_behavior = LaunchBehavior::Minimize;
    global.minecraft.reopen_on_exit = true;
    global.minecraft.reopen_on_crash = true;
    global.minecraft.reopen_on_kill = false;
    global.minecraft.tweaks.enable_gamemode = true;

    let overrides = InstanceOverrides {
        override_window: true,
        window_width: Some(1920),
        window_height: Some(1080),
        start_fullscreen: Some(true),
        use_custom_resolution: Some(true),
        override_tweaks: false,
        // Valor customizado preservado mas inativo porque override_tweaks == false
        tweaks: Some(PerformanceTweaks {
            enable_gamemode: false,
            enable_mangohud: true,
            use_discrete_gpu: true,
            use_zink: true,
            legacy_online_fixes: false,
            local_skins: false,
            ..Default::default()
        }),
        ..Default::default()
    };

    let eff = EffectiveInstanceSettings::resolve(&global, &overrides);
    assert_eq!(eff.window_width, 1920);
    assert_eq!(eff.window_height, 1080);
    assert!(eff.start_fullscreen);
    assert_eq!(eff.window_source, SettingSource::InstanceOverride);

    // Launcher behavior herdado do global
    assert_eq!(eff.on_launch_behavior, LaunchBehavior::Minimize);
    assert_eq!(eff.launcher_behavior_source, SettingSource::Global);

    // Tweaks herdam o global quando override_tweaks está desmarcado
    assert!(eff.tweaks.enable_gamemode);
    assert!(!eff.tweaks.enable_mangohud);
    assert_eq!(eff.tweaks_source, SettingSource::Global);
    assert_eq!(overrides.active_override_count(), 1);
}

#[test]
fn launch_command_supports_fullscreen_and_strips_conflicting_memory_jvm_args() {
    let tmp = TempDir::new().unwrap();
    let paths = test_paths(&tmp);
    let inst =
        InstanceMetadata::new("Survival", "1.21.4", VersionType::Release, "Survival").unwrap();
    let version = sample_modern_version();

    let mut global = LauncherConfig::default();
    global.minecraft.min_memory_mb = 1024;
    global.minecraft.max_memory_mb = 4096;
    global.minecraft.start_fullscreen = true;
    global.minecraft.use_default_jvm_args = false;
    global.minecraft.jvm_args = "-XX:+UseG1GC -Xmx8G -Xms2G".into();

    let effective = EffectiveInstanceSettings::resolve(&global, &InstanceOverrides::default());
    let creds = LaunchCredentials {
        username: "Steve".into(),
        uuid: "00000000-0000-3000-8000-000000000000".into(),
        access_token: "super-secret-token-12345".into(),
        xuid: "xuid".into(),
        user_type: "msa".into(),
        is_offline: false,
    };

    let plan = build_launch_plan(
        &inst,
        &version,
        PathBuf::from("/usr/bin/java"),
        &creds,
        &effective,
        &paths,
        &TargetPlatform::current(),
    )
    .unwrap();

    assert!(plan.game_args.contains(&"--fullscreen".to_string()));
    assert!(!plan.game_args.contains(&"--width".to_string()));
    assert!(plan.jvm_args.contains(&"-Xms1024M".to_string()));
    assert!(plan.jvm_args.contains(&"-Xmx4096M".to_string()));
    assert!(plan.jvm_args.contains(&"-XX:+UseG1GC".to_string()));
    assert!(!plan.jvm_args.contains(&"-Xmx8G".to_string()));
    assert!(!plan.jvm_args.contains(&"-Xms2G".to_string()));
    assert!(!plan.warnings.is_empty());

    let cmd = build_launch_command(&plan, &Default::default());
    let redacted = cmd.redacted_display(&plan.sensitive_values);
    assert!(!redacted.contains("super-secret-token-12345"));
    assert!(redacted.contains("[REDACTED]"));
}

#[test]
fn legacy_options_txt_fullscreen_preserves_other_user_preferences() {
    let tmp = TempDir::new().unwrap();
    let game_dir = tmp.path().join(".minecraft");
    std::fs::create_dir_all(&game_dir).unwrap();
    std::fs::write(
        game_dir.join("options.txt"),
        "music:0.5\nsound:0.8\nfullscreen:false\nfov:0.25\nlang:pt_BR\n",
    )
    .unwrap();

    ensure_legacy_fullscreen_option(&game_dir).unwrap();

    let updated = std::fs::read_to_string(game_dir.join("options.txt")).unwrap();
    assert!(updated.contains("fullscreen:true"));
    assert!(!updated.contains("fullscreen:false"));
    assert!(updated.contains("music:0.5"));
    assert!(updated.contains("sound:0.8"));
    assert!(updated.contains("fov:0.25"));
    assert!(updated.contains("lang:pt_BR"));
}

#[test]
fn linux_wrappers_and_gpu_env_compose_simultaneously_without_shell() {
    let tmp = TempDir::new().unwrap();
    let paths = test_paths(&tmp);
    let inst = InstanceMetadata::new("Modded", "1.21.4", VersionType::Release, "Modded").unwrap();
    let version = sample_modern_version();
    let effective = EffectiveInstanceSettings::resolve(
        &LauncherConfig::default(),
        &InstanceOverrides::default(),
    );
    let creds = LaunchCredentials {
        username: "Alex".into(),
        uuid: "11111111-1111-3111-8111-111111111111".into(),
        access_token: "0".into(),
        xuid: "0".into(),
        user_type: "legacy".into(),
        is_offline: true,
    };
    let plan = build_launch_plan(
        &inst,
        &version,
        PathBuf::from("/usr/lib/jvm/java-21/bin/java"),
        &creds,
        &effective,
        &paths,
        &TargetPlatform::current(),
    )
    .unwrap();

    let gpu_switcheroo = GpuDetectionReport {
        integrated_gpu: Some(GpuDevice {
            name: "Intel UHD".into(),
            vendor: GpuVendor::Intel,
            pci_slot: "0000:00:02.0".into(),
            is_boot_vga: true,
        }),
        discrete_gpu: Some(GpuDevice {
            name: "NVIDIA RTX 4060".into(),
            vendor: GpuVendor::Nvidia,
            pci_slot: "0000:01:00.0".into(),
            is_boot_vga: false,
        }),
        all_gpus: Vec::new(),
        offload_method: GpuOffloadMethod::Switcherooctl,
        switcherooctl_available: true,
        detail: "Dual GPU".into(),
    };

    let caps = sample_caps(
        ToolAvailability::Available,
        ToolAvailability::Available,
        gpu_switcheroo,
        ToolAvailability::Available,
    );
    let tweaks = PerformanceTweaks {
        enable_gamemode: true,
        enable_mangohud: true,
        use_discrete_gpu: true,
        use_zink: true,
        legacy_online_fixes: false,
        local_skins: false,
        ..Default::default()
    };

    let resolved = resolve_performance_tweaks(&tweaks, &caps, false);
    let cmd = build_launch_command(&plan, &resolved);

    // Ordem: switcherooctl launch -> gamemoderun -> mangohud --dlsym -> java ...
    assert_eq!(cmd.program, PathBuf::from("switcherooctl"));
    assert_eq!(cmd.args[0], "launch");
    assert_eq!(cmd.args[1], "/usr/bin/gamemoderun");
    assert_eq!(cmd.args[2], "/usr/bin/mangohud");
    assert_eq!(cmd.args[3], "--dlsym");
    assert_eq!(cmd.args[4], "/usr/lib/jvm/java-21/bin/java");

    // Variáveis Zink apenas no processo filho
    assert_eq!(
        cmd.env
            .get("MESA_LOADER_DRIVER_OVERRIDE")
            .map(String::as_str),
        Some("zink")
    );
    assert_eq!(
        cmd.env.get("__GLX_VENDOR_LIBRARY_NAME").map(String::as_str),
        Some("mesa")
    );
    assert_eq!(
        cmd.env.get("GALLIUM_DRIVER").map(String::as_str),
        Some("zink")
    );
}

#[test]
fn gpu_environment_variables_respect_vendor_and_never_mix_nvidia_into_amd() {
    // 1. AMD discrete -> Mesa DRI_PRIME=1 (zero NVIDIA env vars)
    let amd_report = GpuDetectionReport {
        integrated_gpu: Some(GpuDevice {
            name: "Intel Iris Xe".into(),
            vendor: GpuVendor::Intel,
            pci_slot: "0000:00:02.0".into(),
            is_boot_vga: true,
        }),
        discrete_gpu: Some(GpuDevice {
            name: "AMD Radeon RX 6700M".into(),
            vendor: GpuVendor::Amd,
            pci_slot: "0000:03:00.0".into(),
            is_boot_vga: false,
        }),
        all_gpus: Vec::new(),
        offload_method: GpuOffloadMethod::MesaDriPrime,
        switcherooctl_available: false,
        detail: "Intel + AMD".into(),
    };
    let caps_amd = sample_caps(
        ToolAvailability::NotInstalled,
        ToolAvailability::NotInstalled,
        amd_report,
        ToolAvailability::Available,
    );
    let res_amd = resolve_performance_tweaks(
        &PerformanceTweaks {
            use_discrete_gpu: true,
            ..Default::default()
        },
        &caps_amd,
        false,
    );
    assert_eq!(
        res_amd.env_vars.get("DRI_PRIME").map(String::as_str),
        Some("1")
    );
    assert!(!res_amd.env_vars.contains_key("__NV_PRIME_RENDER_OFFLOAD"));
    assert!(!res_amd.env_vars.contains_key("__VK_LAYER_NV_optimus"));

    // 2. NVIDIA discrete without switcherooctl -> NVIDIA PRIME env vars
    let nv_report = GpuDetectionReport {
        integrated_gpu: Some(GpuDevice {
            name: "Intel UHD".into(),
            vendor: GpuVendor::Intel,
            pci_slot: "0000:00:02.0".into(),
            is_boot_vga: true,
        }),
        discrete_gpu: Some(GpuDevice {
            name: "NVIDIA RTX 3060".into(),
            vendor: GpuVendor::Nvidia,
            pci_slot: "0000:01:00.0".into(),
            is_boot_vga: false,
        }),
        all_gpus: Vec::new(),
        offload_method: GpuOffloadMethod::NvidiaPrime,
        switcherooctl_available: false,
        detail: "Intel + NVIDIA".into(),
    };
    let caps_nv = sample_caps(
        ToolAvailability::NotInstalled,
        ToolAvailability::NotInstalled,
        nv_report,
        ToolAvailability::Available,
    );
    let res_nv = resolve_performance_tweaks(
        &PerformanceTweaks {
            use_discrete_gpu: true,
            ..Default::default()
        },
        &caps_nv,
        false,
    );
    assert_eq!(
        res_nv
            .env_vars
            .get("__NV_PRIME_RENDER_OFFLOAD")
            .map(String::as_str),
        Some("1")
    );
    assert_eq!(
        res_nv
            .env_vars
            .get("__GLX_VENDOR_LIBRARY_NAME")
            .map(String::as_str),
        Some("nvidia")
    );
    assert_eq!(
        res_nv
            .env_vars
            .get("__VK_LAYER_NV_optimus")
            .map(String::as_str),
        Some("NVIDIA_only")
    );
    assert!(!res_nv.env_vars.contains_key("DRI_PRIME"));
}

#[test]
fn unavailable_tools_are_skipped_gracefully_with_warnings() {
    let single_gpu = GpuDetectionReport {
        integrated_gpu: Some(GpuDevice {
            name: "Intel UHD".into(),
            vendor: GpuVendor::Intel,
            pci_slot: "0000:00:02.0".into(),
            is_boot_vga: true,
        }),
        discrete_gpu: None,
        all_gpus: Vec::new(),
        offload_method: GpuOffloadMethod::None,
        switcherooctl_available: false,
        detail: "Single GPU detected".into(),
    };

    let caps = sample_caps(
        ToolAvailability::NotInstalled,
        ToolAvailability::Unavailable("Missing libMangoHud".into()),
        single_gpu,
        ToolAvailability::Unavailable("No Vulkan ICD".into()),
    );

    let res = resolve_performance_tweaks(
        &PerformanceTweaks {
            enable_gamemode: true,
            enable_mangohud: true,
            use_discrete_gpu: true,
            use_zink: true,
            legacy_online_fixes: false,
            local_skins: false,
            ..Default::default()
        },
        &caps,
        true,
    );

    assert!(res.wrappers.is_empty());
    assert!(res.warnings.len() >= 4);
    assert!(res.warnings.iter().any(|w| w.contains("gamemoderun")));
    assert!(res.warnings.iter().any(|w| w.contains("MangoHud")));
    assert!(res.warnings.iter().any(|w| w.contains("Discrete GPU")));
    assert!(res.warnings.iter().any(|w| w.contains("Zink")));
}

#[tokio::test]
async fn headless_supervisor_captures_redacted_logs_and_classifies_exit_codes() {
    let tmp = TempDir::new().unwrap();
    let log_path = tmp.path().join("logs").join("crab-latest.log");
    let lock_dir = tmp.path().join("sup-lock");

    let (shell_prog, ok_args, crash_args, dummy_exe) = if cfg!(windows) {
        (
            PathBuf::from("cmd"),
            vec![
                "/C".into(),
                "echo Starting with secret TOKEN_XYZ_999 & exit /B 0".into(),
            ],
            vec!["/C".into(), "echo Fatal error 1>&2 & exit /B 42".into()],
            PathBuf::from("cmd"),
        )
    } else {
        (
            PathBuf::from("/bin/sh"),
            vec![
                "-c".into(),
                "echo 'Starting with secret TOKEN_XYZ_999'; exit 0".into(),
            ],
            vec!["-c".into(), "echo 'Fatal error' >&2; exit 42".into()],
            PathBuf::from("/bin/true"),
        )
    };

    // 1. Execução com saída normal (code 0) + redação de segredo
    let ok_spec = SupervisorLaunchSpec {
        instance_id: "inst-1".into(),
        instance_name: "TestNormal".into(),
        command: crab_launcher::core::launch::command_builder::LaunchCommand {
            program: shell_prog.clone(),
            args: ok_args,
            env: BTreeMap::new(),
            working_dir: tmp.path().to_path_buf(),
            applied_tweaks: vec!["Feral GameMode (gamemoderun)".into()],
            warnings: Vec::new(),
            windows_high_performance_mode: false,
            windows_process_priority: Default::default(),
            windows_use_discrete_gpu: false,
        },
        log_file_path: log_path.clone(),
        sensitive_values: vec!["TOKEN_XYZ_999".into()],
        reopen_on_exit: false,
        reopen_on_crash: false,
        reopen_on_kill: false,
        launcher_executable: dummy_exe,
        reopen_lock_dir: lock_dir.clone(),
        instance_metadata_path: None,
    };

    let exit_ok = run_supervisor(&ok_spec, false).await.unwrap();
    assert_eq!(exit_ok, ProcessExitKind::Normal);
    let logged = std::fs::read_to_string(&log_path).unwrap();
    assert!(logged.contains("[REDACTED]"));
    assert!(!logged.contains("TOKEN_XYZ_999"));
    assert!(logged.contains("Feral GameMode"));

    // 2. Execução com código de saída diferente de zero -> Crash
    let crash_spec = SupervisorLaunchSpec {
        command: crab_launcher::core::launch::command_builder::LaunchCommand {
            program: shell_prog,
            args: crash_args,
            env: BTreeMap::new(),
            working_dir: tmp.path().to_path_buf(),
            applied_tweaks: Vec::new(),
            warnings: Vec::new(),
            windows_high_performance_mode: false,
            windows_process_priority: Default::default(),
            windows_use_discrete_gpu: false,
        },
        ..ok_spec
    };
    let exit_crash = run_supervisor(&crash_spec, false).await.unwrap();
    assert_eq!(exit_crash, ProcessExitKind::Crash(42));
    assert!(exit_crash.should_reopen(false, true, false));
    assert!(!exit_crash.should_reopen(true, false, true));

    // 3. Classificação de Kill externo vs Kill pelo Crab vs Desconhecido (anormal)
    assert_eq!(
        ProcessExitKind::classify(None, Some(9), false),
        ProcessExitKind::KilledExternally(Some(9))
    );
    assert_eq!(
        ProcessExitKind::classify(None, Some(15), true),
        ProcessExitKind::KilledByLauncher
    );
    assert_eq!(
        ProcessExitKind::classify(None, None, false),
        ProcessExitKind::Crash(-1)
    );
}

#[tokio::test]
async fn config_migration_preserves_v2_preferences_and_persists_toolbar_state() {
    let tmp = TempDir::new().unwrap();
    let paths = test_paths(&tmp);
    std::fs::create_dir_all(&paths.config_dir).unwrap();

    // Simula config.json da versão anterior (schema_version: 2)
    let legacy_json = r#"{
        "schema_version": 2,
        "language": "pt-BR",
        "appearance": {
            "theme_id": "nord"
        },
        "minecraft": {
            "min_memory_mb": 1024,
            "max_memory_mb": 4096,
            "jvm_args": "-XX:+UseG1GC",
            "window_width": 1280,
            "window_height": 720,
            "start_fullscreen": true,
            "on_launch_behavior": "hide",
            "restore_on_exit": false
        }
    }"#;
    std::fs::write(paths.config_file(), legacy_json).unwrap();

    let mut loaded = load_config(&paths).await;
    assert_eq!(loaded.schema_version, CONFIG_SCHEMA_VERSION);
    assert_eq!(loaded.language, "pt-BR");
    assert_eq!(loaded.appearance.theme_id, "nord");
    assert_eq!(loaded.minecraft.min_memory_mb, 1024);
    assert_eq!(loaded.minecraft.max_memory_mb, 4096);
    assert_eq!(loaded.minecraft.jvm_args, "-XX:+UseG1GC");
    assert!(!loaded.minecraft.use_default_jvm_args);
    assert!(loaded.minecraft.start_fullscreen);
    assert_eq!(loaded.minecraft.on_launch_behavior, LaunchBehavior::Hide);
    // `restore_on_exit: false` migrado para `reopen_on_exit` / `reopen_on_crash`
    assert!(!loaded.minecraft.reopen_on_exit);
    assert!(!loaded.minecraft.reopen_on_crash);

    // Persiste preferências da toolbar e barra de status
    loaded.appearance.show_status_bar = false;
    loaded.appearance.show_toolbar_labels = false;
    loaded.appearance.compact_toolbar = true;
    save_config(&paths, &loaded).await.unwrap();

    let reloaded = load_config(&paths).await;
    assert!(!reloaded.appearance.show_status_bar);
    assert!(!reloaded.appearance.show_toolbar_labels);
    assert!(reloaded.appearance.compact_toolbar);

    // Reset Toolbar Layout restaura padrões sem alterar o tema
    let mut reset_cfg = reloaded;
    reset_cfg.appearance.reset_toolbar_layout();
    assert!(reset_cfg.appearance.show_status_bar);
    assert!(reset_cfg.appearance.show_toolbar_labels);
    assert!(!reset_cfg.appearance.compact_toolbar);
    assert_eq!(reset_cfg.appearance.theme_id, "nord");
}

#[test]
fn launch_summary_and_validation_helpers_work_consistently() {
    let tmp = TempDir::new().unwrap();
    let paths = test_paths(&tmp);
    let inst =
        InstanceMetadata::new("LegacyPlay", "1.5.2", VersionType::Release, "LegacyPlay").unwrap();
    let vmeta = sample_legacy_pre16_version();

    // Incremental verification detects missing files quickly
    let missing = verify_required_files_incremental(&vmeta, &paths, &TargetPlatform::current());
    assert!(!missing.is_empty());

    // JVM memory validation for 32-bit vs 64-bit
    assert!(validate_memory_for_java_arch(512, 4096, "x86").is_err());
    assert!(validate_memory_for_java_arch(512, 4096, "amd64").is_ok());
    assert!(validate_memory_for_java_arch(4096, 1024, "amd64").is_err());
    assert_eq!(
        detect_conflicting_jvm_args("-Xms1G -XX:+UseG1GC -Xmx4G").len(),
        2
    );
    let (kept, stripped) = strip_conflicting_memory_args("-Xms1G -XX:+UseG1GC -Xmx4G");
    assert_eq!(kept, vec!["-XX:+UseG1GC"]);
    assert_eq!(stripped, vec!["-Xms1G", "-Xmx4G"]);

    // Launch Summary never exposes secrets and tracks Global vs Instance Override
    let global = LauncherConfig::default();
    let overrides = InstanceOverrides {
        override_memory: true,
        min_memory_mb: Some(1024),
        max_memory_mb: Some(4096),
        ..Default::default()
    };
    let effective = EffectiveInstanceSettings::resolve(&global, &overrides);
    let caps = sample_caps(
        ToolAvailability::Available,
        ToolAvailability::NotInstalled,
        GpuDetectionReport {
            integrated_gpu: None,
            discrete_gpu: None,
            all_gpus: Vec::new(),
            offload_method: GpuOffloadMethod::None,
            switcherooctl_available: false,
            detail: "None".into(),
        },
        ToolAvailability::Unavailable("No Vulkan".into()),
    );
    let summary = build_launch_summary(
        &inst,
        Some(&vmeta),
        &effective,
        "Java 8",
        Some(PathBuf::from("/usr/bin/java")),
        &caps,
        &paths,
        &TargetPlatform::current(),
    );
    assert!(
        summary
            .rows
            .iter()
            .any(|r| r.label == "Maximum RAM" && r.source == "Instance Override")
    );
    assert!(
        summary
            .rows
            .iter()
            .any(|r| r.label == "Fullscreen" && r.source == "Global")
    );
    assert!(!summary.plain_text.contains("token:"));
}
