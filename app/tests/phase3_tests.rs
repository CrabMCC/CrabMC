use crab_launcher::core::auth::account::LaunchCredentials;
use crab_launcher::core::config::LauncherConfig;
use crab_launcher::core::groups::GroupManager;
use crab_launcher::core::instance::{
    EffectiveInstanceSettings, InstanceMetadata, InstanceOverrides,
};
use crab_launcher::core::java::resolver::{required_java_major, select_compatible_runtime};
use crab_launcher::core::java::runtime::{
    JavaRuntime, parse_java_properties_output, parse_major_version,
};
use crab_launcher::core::launch::arguments::substitute_placeholders;
use crab_launcher::core::launch::classpath::{build_classpath_entries, format_classpath};
use crab_launcher::core::launch::console::{ConsoleBuffer, LogLevel, redact_sensitive_text};
use crab_launcher::core::launch::planner::build_launch_plan;
use crab_launcher::core::minecraft::libraries::TargetPlatform;
use crab_launcher::core::minecraft::metadata::{
    ArgumentEntry, AssetIndexRef, DownloadArtifact, JavaVersionRequirement, Library,
    LibraryDownloads, VersionArguments, VersionDownloads, VersionMetadata,
};
use crab_launcher::core::version::VersionType;
use crab_launcher::platform::paths::AppPaths;
use crab_launcher::services::instance_manager::InstanceManager;
use crab_launcher::services::storage::ensure_base_directories;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

#[test]
fn java_version_parsing_and_compatibility_resolution() {
    assert_eq!(parse_major_version("1.8.0_412"), Some(8));
    assert_eq!(parse_major_version("17.0.11"), Some(17));
    assert_eq!(parse_major_version("21.0.5+11-LTS"), Some(21));
    assert_eq!(parse_major_version("25-ea"), Some(25));

    let sample_output = r#"
Property settings:
    java.vendor = Eclipse Adoptium
    java.version = 21.0.5
    os.arch = amd64
openjdk version "21.0.5" 2024-10-15 LTS
"#;
    let parsed = parse_java_properties_output(
        Path::new("/usr/lib/jvm/jdk-21/bin/java"),
        sample_output,
        false,
    )
    .expect("parse java");
    assert_eq!(parsed.major_version, 21);
    assert_eq!(parsed.vendor, "Eclipse Adoptium");
    assert_eq!(parsed.arch, "amd64");

    let runtimes = vec![
        JavaRuntime {
            path: PathBuf::from("/jvm/java8/bin/java"),
            version: "1.8.0_412".into(),
            major_version: 8,
            vendor: "Temurin".into(),
            arch: "amd64".into(),
            is_managed: false,
        },
        JavaRuntime {
            path: PathBuf::from("/jvm/java21/bin/java"),
            version: "21.0.5".into(),
            major_version: 21,
            vendor: "Temurin".into(),
            arch: "amd64".into(),
            is_managed: true,
        },
    ];

    assert_eq!(
        select_compatible_runtime(&runtimes, 21).map(|r| r.major_version),
        Some(21)
    );
    assert_eq!(
        select_compatible_runtime(&runtimes, 17).map(|r| r.major_version),
        Some(21)
    );
    assert_eq!(
        select_compatible_runtime(&runtimes, 8).map(|r| r.major_version),
        Some(8)
    );
}

#[test]
fn placeholder_substitution_rejects_unknown_placeholders() {
    let mut vars = HashMap::new();
    vars.insert("auth_player_name".into(), "Steve".into());

    assert_eq!(
        substitute_placeholders("--username ${auth_player_name}", &vars).expect("ok"),
        "--username Steve"
    );
    assert!(substitute_placeholders("--foo ${unknown_placeholder}", &vars).is_err());
}

#[test]
fn launch_plan_builds_classpath_and_resolves_arguments() {
    let tmp = TempDir::new().expect("tempdir");
    let paths = AppPaths::from_root(tmp.path());
    let platform = TargetPlatform {
        os_name: "linux".into(),
        arch: "x86_64".into(),
        arch_bits: "64".into(),
        os_version: "6.8".into(),
    };

    let version_meta = VersionMetadata {
        id: "1.21.4".into(),
        version_type: "release".into(),
        main_class: Some("net.minecraft.client.main.Main".into()),
        asset_index: AssetIndexRef {
            id: "19".into(),
            sha1: "abc".into(),
            size: 10,
            total_size: Some(100),
            url: "https://example.invalid/19.json".into(),
        },
        assets: Some("19".into()),
        downloads: VersionDownloads {
            client: DownloadArtifact {
                path: None,
                sha1: Some("def".into()),
                size: Some(100),
                url: "https://example.invalid/client.jar".into(),
            },
            server: None,
        },
        libraries: vec![Library {
            name: "org.slf4j:slf4j-api:2.0.9".into(),
            downloads: Some(LibraryDownloads {
                artifact: Some(DownloadArtifact {
                    path: Some("org/slf4j/slf4j-api/2.0.9/slf4j-api-2.0.9.jar".into()),
                    sha1: None,
                    size: None,
                    url: "https://example.invalid/slf4j.jar".into(),
                }),
                classifiers: None,
            }),
            url: None,
            rules: Vec::new(),
            natives: None,
            extract: None,
        }],
        java_version: Some(JavaVersionRequirement {
            component: Some("java-runtime-delta".into()),
            major_version: 21,
        }),
        arguments: Some(VersionArguments {
            jvm: vec![
                ArgumentEntry::Simple("-Djava.library.path=${natives_directory}".into()),
                ArgumentEntry::Simple("-cp".into()),
                ArgumentEntry::Simple("${classpath}".into()),
            ],
            game: vec![
                ArgumentEntry::Simple("--username".into()),
                ArgumentEntry::Simple("${auth_player_name}".into()),
                ArgumentEntry::Simple("--accessToken".into()),
                ArgumentEntry::Simple("${auth_access_token}".into()),
                ArgumentEntry::Simple("--gameDir".into()),
                ArgumentEntry::Simple("${game_directory}".into()),
            ],
        }),
        minecraft_arguments: None,
        logging: None,
    };

    assert_eq!(required_java_major(&version_meta), 21);

    let cp_entries = build_classpath_entries(&version_meta, &paths, &platform);
    assert_eq!(cp_entries.len(), 2);
    assert!(format_classpath(&cp_entries).contains("slf4j-api-2.0.9.jar"));
    assert!(format_classpath(&cp_entries).contains("1.21.4.jar"));

    let inst = InstanceMetadata::new("Survival", "1.21.4", VersionType::Release, "Survival")
        .expect("inst");
    let creds = LaunchCredentials {
        username: "Steve".into(),
        uuid: "00000000000000000000000000000000".into(),
        access_token: "super-secret-token-123".into(),
        xuid: "xuid123".into(),
        user_type: "msa".into(),
        is_offline: false,
    };
    let global = LauncherConfig::default();
    let effective = EffectiveInstanceSettings::resolve(&global, &inst.overrides);

    let plan = build_launch_plan(
        &inst,
        &version_meta,
        PathBuf::from("/usr/bin/java"),
        &creds,
        &effective,
        &paths,
        &platform,
    )
    .expect("plan");

    assert_eq!(plan.main_class, "net.minecraft.client.main.Main");
    assert!(plan.jvm_args.iter().any(|a| a == "-Xmx2048M"));
    assert!(plan.game_args.contains(&"Steve".to_string()));
    assert!(
        plan.sensitive_values
            .contains(&"super-secret-token-123".to_string())
    );
}

#[test]
fn global_and_per_instance_override_resolution_and_validation() {
    let mut global = LauncherConfig::default();
    global.minecraft.min_memory_mb = 512;
    global.minecraft.max_memory_mb = 2048;
    assert!(global.validate().is_ok());

    let overrides = InstanceOverrides {
        override_memory: true,
        min_memory_mb: Some(1024),
        max_memory_mb: Some(4096),
        override_window: true,
        window_width: Some(1280),
        window_height: Some(720),
        ..Default::default()
    };

    let effective = EffectiveInstanceSettings::resolve(&global, &overrides);
    assert_eq!(effective.min_memory_mb, 1024);
    assert_eq!(effective.max_memory_mb, 4096);
    assert_eq!(effective.window_width, 1280);
    assert_eq!(effective.window_height, 720);

    global.minecraft.max_memory_mb = 256; // menor que min_memory_mb
    assert!(global.validate().is_err());
}

#[test]
fn console_buffer_is_bounded_and_redacts_secrets() {
    let redacted = redact_sensitive_text(
        "Launching with --accessToken eyJhbGciOi --username Steve",
        &["eyJhbGciOi".to_string()],
    );
    assert!(!redacted.contains("eyJhbGciOi"));
    assert!(redacted.contains("[REDACTED]"));

    let mut buf = ConsoleBuffer::new(3);
    for i in 0..5 {
        buf.push(LogLevel::Info, format!("line {i}"));
    }
    assert_eq!(buf.entries().len(), 3);
    assert_eq!(buf.entries()[0].message, "line 2");
}

#[tokio::test]
async fn groups_lifecycle_persistence_and_safe_deletion() {
    let tmp = TempDir::new().expect("tempdir");
    let paths = AppPaths::from_root(tmp.path());
    ensure_base_directories(&paths).await.expect("base dirs");

    let gm = GroupManager::new(paths.clone());
    let im = InstanceManager::new(paths.clone());

    let g1 = gm.create_group("Survival").await.expect("g1");
    let g2 = gm.create_group("Snapshots").await.expect("g2");
    assert!(gm.create_group("survival").await.is_err()); // duplicado case-insensitive

    gm.set_collapsed(&g2.id, true).await.expect("collapse");
    let moved = gm.move_group(&g2.id, true).await.expect("move up");
    assert_eq!(moved[0].id, g2.id);
    assert!(moved[0].collapsed);

    let inst = im
        .create_instance("My World", "1.21.4", VersionType::Release)
        .await
        .expect("inst");
    im.set_instance_group(&inst.id, Some(g1.id.clone()))
        .await
        .expect("assign");

    // Excluir grupo move a instância para Ungrouped sem apagar arquivos
    gm.delete_group(&g1.id).await.expect("del group");
    im.clear_group_from_instances(&g1.id).await.expect("clear");

    let reloaded_inst = im.find_by_id(&inst.id).await.expect("still exists");
    assert!(reloaded_inst.group_id.is_none());
    assert!(paths.instance_game_dir(&reloaded_inst.dir_name).is_dir());
}

#[test]
fn local_qr_code_generation_produces_valid_square_matrix() {
    let (width, modules) =
        crab_launcher::core::auth::microsoft::generate_qr_matrix("https://www.microsoft.com/link")
            .expect("qr");
    assert!(width >= 21);
    assert_eq!(modules.len(), width * width);
    assert!(modules.iter().any(|&m| m));
    assert!(modules.iter().any(|&m| !m));
}

#[tokio::test]
async fn offline_accounts_validation_deterministic_uuid_and_persistence() {
    use crab_launcher::core::auth::account::{
        AccountKind, offline_player_uuid, validate_offline_username,
    };
    use crab_launcher::core::auth::minecraft::AccountManager;
    use crab_launcher::core::auth::token_store::OsTokenStore;
    use crab_launcher::services::http::build_http_client;

    assert!(validate_offline_username("ab").is_err());
    assert!(validate_offline_username("way_too_long_username").is_err());
    assert!(validate_offline_username("bad-name!").is_err());
    assert_eq!(
        validate_offline_username("Steve_01").expect("ok"),
        "Steve_01"
    );

    let u1 = offline_player_uuid("Steve");
    let u2 = offline_player_uuid("Steve");
    assert_eq!(u1, u2);
    assert_eq!(u1.len(), 32);

    let tmp = TempDir::new().expect("tempdir");
    let paths = AppPaths::from_root(tmp.path());
    ensure_base_directories(&paths).await.expect("base dirs");

    let client = build_http_client().expect("http");
    let store = OsTokenStore::in_memory();
    let mgr = AccountManager::new(client, paths.clone(), store);

    let a1 = mgr.create_offline_account("PlayerOne").await.expect("a1");
    assert_eq!(a1.kind, AccountKind::Offline);
    assert!(a1.is_default);
    assert!(mgr.create_offline_account("playerone").await.is_err());

    let a2 = mgr.create_offline_account("PlayerTwo").await.expect("a2");
    assert!(!a2.is_default);

    mgr.set_default_account(&a2.id).await.expect("set default");

    let creds = mgr.resolve_launch_credentials(None).await.expect("creds");
    assert_eq!(creds.username, "PlayerTwo");
    assert_eq!(creds.uuid, offline_player_uuid("PlayerTwo"));
    assert!(creds.is_offline);
}

#[test]
fn legacy_minecraft_1_0_and_1_12_arguments_resolve_auth_session_and_game_assets() {
    let tmp = TempDir::new().expect("tempdir");
    let paths = AppPaths::from_root(tmp.path());
    let platform = TargetPlatform {
        os_name: "linux".into(),
        arch: "x86_64".into(),
        arch_bits: "64".into(),
        os_version: "6.8".into(),
    };

    let mc_1_0_meta = VersionMetadata {
        id: "1.0".into(),
        version_type: "release".into(),
        main_class: Some("net.minecraft.launchwrapper.Launch".into()),
        asset_index: AssetIndexRef {
            id: "pre-1.6".into(),
            sha1: "abc".into(),
            size: 10,
            total_size: Some(100),
            url: "https://example.invalid/pre-1.6.json".into(),
        },
        assets: Some("pre-1.6".into()),
        downloads: VersionDownloads {
            client: DownloadArtifact {
                path: None,
                sha1: Some("def".into()),
                size: Some(100),
                url: "https://example.invalid/1.0.jar".into(),
            },
            server: None,
        },
        libraries: Vec::new(),
        java_version: None,
        arguments: None,
        minecraft_arguments: Some(
            "${auth_player_name} ${auth_session} --gameDir ${game_directory} --assetsDir ${game_assets}"
                .into(),
        ),
        logging: None,
    };

    let inst = InstanceMetadata::new("Legacy 1.0", "1.0", VersionType::Release, "Legacy 1.0")
        .expect("inst");
    let global = LauncherConfig::default();
    let effective = EffectiveInstanceSettings::resolve(&global, &inst.overrides);

    // 1. Sessão offline: auth_session = "0" e game_assets = assets/virtual/legacy
    let offline_creds = LaunchCredentials {
        username: "Steve".into(),
        uuid: "00000000000000000000000000000000".into(),
        access_token: "0".into(),
        xuid: "0".into(),
        user_type: "legacy".into(),
        is_offline: true,
    };
    let offline_plan = build_launch_plan(
        &inst,
        &mc_1_0_meta,
        PathBuf::from("/usr/bin/java"),
        &offline_creds,
        &effective,
        &paths,
        &platform,
    )
    .expect("offline 1.0 plan");

    assert_eq!(offline_plan.required_java_major, 8);
    assert_eq!(offline_plan.game_args[0], "Steve");
    assert_eq!(offline_plan.game_args[1], "0");
    assert!(
        std::path::Path::new(&offline_plan.game_args[5])
            .ends_with(std::path::Path::new("assets/virtual/legacy"))
    );

    // 2. Sessão online: auth_session = "token:<access_token>:<uuid>"
    let online_creds = LaunchCredentials {
        username: "Steve".into(),
        uuid: "1234567890abcdef1234567890abcdef".into(),
        access_token: "tok_abc".into(),
        xuid: "xuid".into(),
        user_type: "msa".into(),
        is_offline: false,
    };
    let online_plan = build_launch_plan(
        &inst,
        &mc_1_0_meta,
        PathBuf::from("/usr/bin/java"),
        &online_creds,
        &effective,
        &paths,
        &platform,
    )
    .expect("online 1.0 plan");
    assert_eq!(
        online_plan.game_args[1],
        "token:tok_abc:1234567890abcdef1234567890abcdef"
    );
}

#[test]
fn mojang_java_catalog_normalization_and_config_v1_migration() {
    use crab_launcher::core::config::{CONFIG_SCHEMA_VERSION, LauncherConfig, ProxyMode};
    use crab_launcher::core::java::providers::JavaProviderKind;
    use crab_launcher::core::java::providers::mojang::normalize_mojang_catalog;

    let fixture = r#"{
        "linux": {
            "java-runtime-delta": [
                {
                    "manifest": { "sha1": "abc123", "size": 500, "url": "https://example.invalid/delta.json" },
                    "version": { "name": "21.0.3", "released": "2024-04-16T00:00:00+00:00" }
                }
            ],
            "jre-legacy": [
                {
                    "manifest": { "sha1": "def456", "size": 400, "url": "https://example.invalid/jre8.json" },
                    "version": { "name": "8u51", "released": "2015-07-14T00:00:00+00:00" }
                }
            ]
        }
    }"#;

    let raw = serde_json::from_str(fixture).expect("parse mojang catalog");
    let builds = normalize_mojang_catalog(&raw, "linux");
    assert_eq!(builds.len(), 2);
    assert_eq!(builds[0].provider, JavaProviderKind::Mojang);
    assert_eq!(builds[0].major_version, 21);
    assert_eq!(builds[0].component.as_deref(), Some("java-runtime-delta"));
    assert_eq!(builds[1].major_version, 8);

    // Migração compatível de config.json v1 (sem general/appearance/tools/proxy)
    let legacy_cfg_json = r#"{ "language": "pt-BR" }"#;
    let migrated: LauncherConfig = serde_json::from_str(legacy_cfg_json).expect("migrate");
    assert_eq!(migrated.schema_version, CONFIG_SCHEMA_VERSION);
    assert_eq!(migrated.language, "pt-BR");
    assert_eq!(migrated.proxy.mode, ProxyMode::System);
    assert!(migrated.validate().is_ok());
}

#[tokio::test]
async fn copy_instance_and_import_custom_icon() {
    let tmp = TempDir::new().expect("tempdir");
    let paths = AppPaths::from_root(tmp.path());
    ensure_base_directories(&paths).await.expect("base dirs");

    let im = InstanceManager::new(paths.clone());
    let src = im
        .create_instance("Original", "1.21.4", VersionType::Release)
        .await
        .expect("create");

    // Cria um arquivo de mundo na instância original
    let world_file = paths
        .instance_game_dir(&src.dir_name)
        .join("saves/world1.dat");
    tokio::fs::write(&world_file, b"world-data")
        .await
        .expect("write world");

    // Importa ícone PNG válido e rejeita extensão inválida
    let bad_icon = tmp.path().join("bad.exe");
    tokio::fs::write(&bad_icon, b"nope").await.expect("bad");
    assert!(im.import_instance_icon(&src.id, &bad_icon).await.is_err());

    let good_icon = tmp.path().join("custom.png");
    image::RgbaImage::from_pixel(1, 1, image::Rgba([255, 128, 0, 255]))
        .save(&good_icon)
        .expect("good");
    let updated = im
        .import_instance_icon(&src.id, &good_icon)
        .await
        .expect("import icon");
    assert!(updated.icon_key.is_some());

    // Copia instância com saves=true e screenshots=false
    let copied = im
        .copy_instance(&src.id, "Original Copy", None, true, true, false, false)
        .await
        .expect("copy");
    assert_ne!(copied.id, src.id);
    assert_ne!(copied.dir_name, src.dir_name);
    assert_eq!(copied.icon_key, updated.icon_key);
    assert!(
        paths
            .instance_game_dir(&copied.dir_name)
            .join("saves/world1.dat")
            .is_file()
    );
    assert!(world_file.is_file());
}

#[tokio::test]
async fn modloader_composition_catalog_parsing_and_local_mods() {
    use crab_launcher::core::components::model::{ModloaderKind, ModloaderSpec};
    use crab_launcher::core::components::profile::{
        LoaderProfile, compose_version_metadata, resolve_instance_components,
    };
    use crab_launcher::core::modloaders::forge::parse_forge_maven_versions;
    use crab_launcher::core::modloaders::neoforge::parse_neoforge_maven_versions;
    use crab_launcher::core::mods::manager::{list_local_mods, toggle_local_mod};
    use std::io::Write;

    // 1. Forge & NeoForge Maven metadata parsing
    let forge_xml = "<versions><version>1.20.1-47.2.0</version><version>1.20.1-47.3.0</version><version>1.21.1-52.0.1</version></versions>";
    let forge_list = parse_forge_maven_versions(forge_xml, "1.20.1", Some("47.3.0"));
    assert_eq!(forge_list.len(), 2);
    assert_eq!(forge_list[0].version, "47.3.0");
    assert!(forge_list[0].recommended);

    let nf_xml = "<versions><version>21.1.70</version><version>21.1.72</version><version>20.4.200</version></versions>";
    let nf_list = parse_neoforge_maven_versions(nf_xml, "1.21.1");
    assert_eq!(nf_list.len(), 2);
    assert_eq!(nf_list[0].version, "21.1.72");
    assert!(nf_list[0].recommended);

    // 2. Composição de metadados (precedência de mainClass e deduplicação de biblioteca)
    let base = VersionMetadata {
        id: "1.21.1".into(),
        version_type: "release".into(),
        main_class: Some("net.minecraft.client.main.Main".into()),
        asset_index: AssetIndexRef {
            id: "17".into(),
            sha1: "a".into(),
            size: 1,
            total_size: None,
            url: "https://example.invalid/17.json".into(),
        },
        assets: Some("17".into()),
        downloads: VersionDownloads {
            client: DownloadArtifact {
                path: None,
                sha1: None,
                size: None,
                url: "https://example.invalid/client.jar".into(),
            },
            server: None,
        },
        libraries: vec![
            Library {
                name: "org.lwjgl:lwjgl:3.3.3".into(),
                downloads: None,
                url: None,
                rules: Vec::new(),
                natives: None,
                extract: None,
            },
            Library {
                name: "org.ow2.asm:asm:9.6".into(),
                downloads: None,
                url: None,
                rules: Vec::new(),
                natives: None,
                extract: None,
            },
        ],
        java_version: Some(JavaVersionRequirement {
            component: None,
            major_version: 21,
        }),
        arguments: Some(VersionArguments::default()),
        minecraft_arguments: None,
        logging: None,
    };

    let fabric_profile = LoaderProfile {
        id: "fabric-loader-0.16.9-1.21.1".into(),
        inherits_from: Some("1.21.1".into()),
        main_class: Some("net.fabricmc.loader.impl.launch.knot.KnotClient".into()),
        arguments: None,
        minecraft_arguments: None,
        libraries: vec![Library {
            name: "org.ow2.asm:asm:9.7".into(),
            downloads: None,
            url: Some("https://maven.fabricmc.net/".into()),
            rules: Vec::new(),
            natives: None,
            extract: None,
        }],
    };

    let composed = compose_version_metadata(&base, Some(&fabric_profile));
    assert_eq!(
        composed.main_class.as_deref(),
        Some("net.fabricmc.loader.impl.launch.knot.KnotClient")
    );
    // `org.ow2.asm:asm:9.7` substitui `9.6` sem duplicar!
    assert_eq!(composed.libraries.len(), 2);
    assert!(
        composed
            .libraries
            .iter()
            .any(|l| l.name == "org.ow2.asm:asm:9.7")
    );

    let mut inst = InstanceMetadata::new(
        "Fabric 1.21.1",
        "1.21.1",
        VersionType::Release,
        "Fabric 1.21.1",
    )
    .expect("inst");
    inst.modloader_spec = Some(ModloaderSpec {
        kind: ModloaderKind::Fabric,
        version: "0.16.9".into(),
    });
    let comps = resolve_instance_components(&inst, Some(&composed));
    assert_eq!(comps.len(), 3);
    assert_eq!(comps[1].name, "LWJGL 3");
    assert_eq!(comps[2].name, "Fabric Loader");

    // 3. Leitura segura de `fabric.mod.json` e toggle reversível `.jar` <-> `.jar.disabled`
    let tmp = TempDir::new().expect("tempdir");
    let mods_dir = tmp.path().join("mods");
    std::fs::create_dir_all(&mods_dir).expect("mkdir");
    let jar_path = mods_dir.join("sodium.jar");
    {
        let file = std::fs::File::create(&jar_path).expect("jar");
        let mut zip = zip::ZipWriter::new(file);
        zip.start_file("fabric.mod.json", zip::write::SimpleFileOptions::default())
            .expect("entry");
        zip.write_all(br#"{"id":"sodium","name":"Sodium","version":"0.6.0"}"#)
            .expect("write");
        zip.finish().expect("finish");
    }

    let mods = list_local_mods(&mods_dir, Some(ModloaderKind::Fabric));
    assert_eq!(mods.len(), 1);
    assert_eq!(mods[0].name, "Sodium");
    assert_eq!(mods[0].loader, Some(ModloaderKind::Fabric));
    assert!(mods[0].enabled);
    assert!(mods[0].warning.is_none());

    // Aviso de incompatibilidade quando a instância é Forge
    let mismatch = list_local_mods(&mods_dir, Some(ModloaderKind::Forge));
    assert!(mismatch[0].warning.is_some());

    // Desabilita e reabilita
    let disabled_name = toggle_local_mod(&mods_dir, "sodium.jar")
        .await
        .expect("disable");
    assert_eq!(disabled_name, "sodium.jar.disabled");
    let reenabled_name = toggle_local_mod(&mods_dir, &disabled_name)
        .await
        .expect("enable");
    assert_eq!(reenabled_name, "sodium.jar");
}

#[test]
fn theme_engine_loads_5_official_themes_and_rejects_path_traversal() {
    use crab_launcher::core::themes::loader::{
        discover_and_load_themes, parse_and_validate_manifest,
    };

    let tmp = TempDir::new().expect("tempdir");
    let themes = discover_and_load_themes(tmp.path());
    let ids: Vec<&str> = themes.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(
        ids,
        vec![
            "crab-light",
            "crab-dark",
            "amoled",
            "cosmos",
            "evergreen",
            "warm-paper",
            "nord",
            "legacy",
            "deep-dark",
            "vice",
            "graphite",
            "catppuccin-mocha",
            "tokyo-night",
            "gruvbox",
            "obsidian"
        ]
    );

    let custom_dir = tmp.path().join("my-custom");
    std::fs::create_dir_all(&custom_dir).expect("mkdir");
    std::fs::write(
        custom_dir.join("theme.toml"),
        r##"
schema_version = 1
[metadata]
id = "my-custom"
name = "My Custom"
base = "nord"
[colors]
accent = "#ff00aa"
"##,
    )
    .expect("write");

    let with_custom = discover_and_load_themes(tmp.path());
    let custom = with_custom
        .iter()
        .find(|t| t.id == "my-custom")
        .expect("custom loaded");
    assert!(!custom.is_builtin);
    assert_eq!(custom.accent.r, 255);
    assert_eq!(custom.accent.g, 0);
    assert_eq!(custom.accent.b, 170);

    let bad_toml = r#"
schema_version = 1
[metadata]
id = "evil"
name = "Evil"
[wallpaper]
enabled = true
path = "../../etc/passwd"
"#;
    assert!(parse_and_validate_manifest(bad_toml).is_err());
}
