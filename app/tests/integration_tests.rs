use crab_launcher::core::installation::installer::InstanceInstaller;
use crab_launcher::core::installation::planner::InstallationPlanner;
use crab_launcher::core::instance::{
    CURRENT_SCHEMA_VERSION, InstallationStatus, InstanceMetadata, sanitize_dir_name,
    validate_instance_name,
};
use crab_launcher::core::manifest::{ManifestSource, VersionManifest};
use crab_launcher::core::minecraft::assets::AssetIndex;
use crab_launcher::core::minecraft::libraries::{
    TargetPlatform, maven_coordinate_to_path, resolve_libraries, rules_allow,
};
use crab_launcher::core::minecraft::metadata::{
    DownloadArtifact, Library, LibraryDownloads, LibraryRule, OsRule, RuleAction, VersionMetadata,
};
use crab_launcher::core::minecraft::natives::extract_native_archive;
use crab_launcher::core::version::VersionType;
use crab_launcher::platform::paths::AppPaths;
use crab_launcher::services::download::{DownloadManager, DownloadRequest};
use crab_launcher::services::http::build_http_client;
use crab_launcher::services::instance_manager::InstanceManager;
use crab_launcher::services::integrity::{FileIntegrity, compute_sha1, verify_file};
use crab_launcher::services::manifest_service::ManifestService;
use crab_launcher::services::storage::{ensure_base_directories, load_config, write_json_atomic};
use sha1::{Digest, Sha1};
use std::collections::HashMap;
use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

fn sha1_hex(data: &[u8]) -> String {
    let mut h = Sha1::new();
    h.update(data);
    hex::encode(h.finalize())
}

/// Servidor HTTP local minimalista para testes determinísticos de download e instalação.
async fn spawn_mock_http_server(
    routes: HashMap<String, Vec<u8>>,
) -> (String, Arc<AtomicUsize>, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let routes = Arc::new(routes);
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_clone = Arc::clone(&hits);

    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let routes = Arc::clone(&routes);
            let hits = Arc::clone(&hits_clone);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let Ok(n) = socket.read(&mut buf).await else {
                    return;
                };
                if n == 0 {
                    return;
                }
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or("/");

                hits.fetch_add(1, Ordering::Relaxed);

                if let Some(body) = routes.get(path) {
                    let header = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = socket.write_all(header.as_bytes()).await;
                    let _ = socket.write_all(body).await;
                } else {
                    let _ = socket
                        .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                }
            });
        }
    });

    (format!("http://{addr}"), hits, handle)
}

#[tokio::test]
async fn instance_lifecycle_isolation_collision_and_interrupted_recovery() {
    let tmp = TempDir::new().expect("tempdir");
    let paths = AppPaths::from_root(tmp.path());
    ensure_base_directories(&paths).await.expect("base dirs");

    let manager = InstanceManager::new(paths.clone());

    let inst1 = manager
        .create_instance("Survival", "1.21.4", VersionType::Release)
        .await
        .expect("create 1");
    let inst2 = manager
        .create_instance("Survival", "1.21.4", VersionType::Release)
        .await
        .expect("create 2");

    assert_eq!(inst1.schema_version, CURRENT_SCHEMA_VERSION);
    assert_eq!(inst1.dir_name, "Survival");
    assert_eq!(inst2.dir_name, "Survival-2");
    assert_ne!(inst1.id, inst2.id);

    // Verifica estrutura .minecraft isolada sem arquivos vazios indevidos
    let game_dir = paths.instance_game_dir(&inst1.dir_name);
    assert!(game_dir.join("saves").is_dir());
    assert!(game_dir.join("mods").is_dir());
    assert!(!game_dir.join("options.txt").exists());
    assert!(!game_dir.join("servers.dat").exists());

    // Renomear não move o diretório físico
    let renamed = manager
        .rename_instance(&inst1.id, "Hardcore World")
        .await
        .expect("rename");
    assert_eq!(renamed.name, "Hardcore World");
    assert_eq!(renamed.dir_name, "Survival");

    // Simula instalação interrompida (`installing`) e verifica recuperação para `incomplete`
    manager
        .update_installation_status(&inst1.id, InstallationStatus::Installing, None)
        .await
        .expect("set installing");

    let reloaded = InstanceManager::new(paths.clone())
        .list_instances()
        .await
        .expect("reload");
    let recovered = reloaded.iter().find(|i| i.id == inst1.id).expect("found");
    assert_eq!(
        recovered.installation.status,
        InstallationStatus::Incomplete
    );

    // Exclusão remove apenas a instância alvo
    manager.delete_instance(&inst1.id).await.expect("delete");
    assert!(!paths.instance_dir(&inst1.dir_name).exists());
    assert!(paths.instance_dir(&inst2.dir_name).exists());
}

#[test]
fn directory_sanitization_and_name_validation_prevent_traversal() {
    assert!(validate_instance_name("").is_err());
    assert!(validate_instance_name("   ").is_err());
    assert!(validate_instance_name("bad\nname").is_err());
    assert!(validate_instance_name(&"a".repeat(65)).is_err());

    let traversal = sanitize_dir_name("../../etc/passwd");
    assert!(!traversal.contains(".."));
    assert!(!traversal.contains('/'));
    assert!(!traversal.contains('\\'));
    assert_eq!(sanitize_dir_name("CON"), "instance");
    assert_eq!(sanitize_dir_name("..."), "instance");
    assert_eq!(sanitize_dir_name("My Survival: 1.21"), "My Survival_ 1.21");
}

#[test]
fn metadata_serialization_matches_versioned_schema() {
    let meta = InstanceMetadata::new("Survival", "1.21.4", VersionType::Release, "Survival")
        .expect("meta");
    let json = serde_json::to_value(&meta).expect("to_value");
    assert_eq!(json["schema_version"], 1);
    assert_eq!(json["name"], "Survival");
    assert_eq!(json["minecraft_version"], "1.21.4");
    assert_eq!(json["version_type"], "release");
    assert!(json["modloader"].is_null());
    assert_eq!(json["installation"]["status"], "not_installed");
}

#[test]
fn library_rules_and_maven_resolution() {
    assert_eq!(
        maven_coordinate_to_path("org.lwjgl:lwjgl:3.3.3", None).as_deref(),
        Some("org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3.jar")
    );
    assert_eq!(
        maven_coordinate_to_path("org.lwjgl:lwjgl:3.3.3", Some("natives-linux")).as_deref(),
        Some("org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-linux.jar")
    );

    let linux = TargetPlatform {
        os_name: "linux".to_string(),
        arch: "x86_64".to_string(),
        arch_bits: "64".to_string(),
        os_version: "6.8".to_string(),
    };

    let only_windows = vec![LibraryRule {
        action: RuleAction::Allow,
        os: Some(OsRule {
            name: Some("windows".to_string()),
            arch: None,
            version: None,
        }),
        features: None,
    }];
    assert!(!rules_allow(&only_windows, &linux, &HashMap::new()));

    let mut classifiers = HashMap::new();
    classifiers.insert(
        "natives-linux".to_string(),
        DownloadArtifact {
            path: Some("org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-linux.jar".to_string()),
            sha1: Some("deadbeef".to_string()),
            size: Some(42),
            url: "https://example.invalid/native.jar".to_string(),
        },
    );
    let mut natives_map = HashMap::new();
    natives_map.insert("linux".to_string(), "natives-linux".to_string());

    let libs = vec![
        Library {
            name: "org.lwjgl:lwjgl:3.3.3".to_string(),
            downloads: Some(LibraryDownloads {
                artifact: Some(DownloadArtifact {
                    path: Some("org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3.jar".to_string()),
                    sha1: Some("abcd".to_string()),
                    size: Some(10),
                    url: "https://example.invalid/lwjgl.jar".to_string(),
                }),
                classifiers: Some(classifiers),
            }),
            url: None,
            rules: Vec::new(),
            natives: Some(natives_map),
            extract: None,
        },
        Library {
            name: "com.example:win-only:1.0".to_string(),
            downloads: None,
            url: None,
            rules: only_windows,
            natives: None,
            extract: None,
        },
    ];

    let resolved = resolve_libraries(&libs, &linux, &HashMap::new());
    assert_eq!(resolved.len(), 2);
    assert!(!resolved[0].is_native);
    assert!(resolved[1].is_native);
}

#[test]
fn native_extraction_blocks_zip_slip() {
    let tmp = TempDir::new().expect("tempdir");
    let zip_path = tmp.path().join("malicious.jar");
    let out_dir = tmp.path().join("out");

    {
        let file = std::fs::File::create(&zip_path).expect("create zip");
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("../escape.so", options).expect("start file");
        zip.write_all(b"evil").expect("write");
        zip.finish().expect("finish");
    }

    let err = extract_native_archive(&zip_path, &out_dir, &[]);
    assert!(err.is_err());
    assert!(!tmp.path().join("escape.so").exists());
}

#[tokio::test]
async fn corrupted_config_and_instance_files_are_handled_gracefully() {
    let tmp = TempDir::new().expect("tempdir");
    let paths = AppPaths::from_root(tmp.path());
    ensure_base_directories(&paths).await.expect("base dirs");

    tokio::fs::write(paths.config_file(), b"{ broken json")
        .await
        .expect("write broken config");
    let cfg = load_config(&paths).await;
    assert_eq!(cfg.language, "en");

    let broken_dir = paths.instance_dir("broken-id");
    tokio::fs::create_dir_all(&broken_dir)
        .await
        .expect("mkdir broken");
    tokio::fs::write(broken_dir.join("instance.json"), b"not valid json")
        .await
        .expect("write broken instance");

    let manager = InstanceManager::new(paths.clone());
    manager
        .create_instance("Healthy", "1.21.4", VersionType::Release)
        .await
        .expect("create healthy");

    let list = manager.list_instances().await.expect("list");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].name, "Healthy");
}

#[tokio::test]
async fn manifest_filters_supported_types_sorts_newest_first_and_falls_back_to_cache() {
    let tmp = TempDir::new().expect("tempdir");
    let paths = AppPaths::from_root(tmp.path());
    ensure_base_directories(&paths).await.expect("base dirs");

    let sample_json = r#"{
        "latest": { "release": "1.21.4", "snapshot": "25w02a" },
        "versions": [
            {
                "id": "1.20.4",
                "type": "release",
                "url": "https://example.invalid/1.20.4.json",
                "time": "2023-12-07T12:00:00+00:00",
                "releaseTime": "2023-12-07T12:00:00+00:00"
            },
            {
                "id": "b1.7.3",
                "type": "old_beta",
                "url": "https://example.invalid/b1.7.3.json",
                "time": "2011-07-08T12:00:00+00:00",
                "releaseTime": "2011-07-08T12:00:00+00:00"
            },
            {
                "id": "25w02a",
                "type": "snapshot",
                "url": "https://example.invalid/25w02a.json",
                "time": "2025-01-08T12:00:00+00:00",
                "releaseTime": "2025-01-08T12:00:00+00:00"
            },
            {
                "id": "1.21.4",
                "type": "release",
                "url": "https://example.invalid/1.21.4.json",
                "time": "2024-12-03T12:00:00+00:00",
                "releaseTime": "2024-12-03T12:00:00+00:00"
            }
        ]
    }"#;

    let manifest: VersionManifest = serde_json::from_str(sample_json).expect("parse manifest");
    write_json_atomic(&paths.manifest_cache_file(), &manifest)
        .await
        .expect("write cache");

    let client = build_http_client().expect("http client");
    let service = ManifestService::with_url(client, paths.clone(), "http://127.0.0.1:1/manifest");

    let loaded = service.fetch_or_cached().await.expect("cache fallback");
    assert_eq!(loaded.source, ManifestSource::CacheFallback);

    let ids: Vec<String> = loaded
        .manifest
        .supported_versions()
        .into_iter()
        .map(|v| v.id)
        .collect();
    assert_eq!(ids, vec!["25w02a", "1.21.4", "1.20.4"]);
}

#[tokio::test]
async fn end_to_end_install_reuse_shared_cache_and_repair_corrupted_file() {
    let tmp = TempDir::new().expect("tempdir");
    let paths = AppPaths::from_root(tmp.path());
    ensure_base_directories(&paths).await.expect("base dirs");

    // Prepara artefatos determinísticos
    let client_bytes = b"fake-minecraft-client-jar-content".to_vec();
    let client_sha1 = sha1_hex(&client_bytes);

    let lib_bytes = b"fake-library-jar-content".to_vec();
    let lib_sha1 = sha1_hex(&lib_bytes);

    let asset_bytes = b"fake-asset-sound-data".to_vec();
    let asset_sha1 = sha1_hex(&asset_bytes);
    let asset_prefix = &asset_sha1[0..2];

    let asset_index_json = format!(
        r#"{{
            "objects": {{
                "minecraft/sounds/click.ogg": {{ "hash": "{asset_sha1}", "size": {} }},
                "minecraft/sounds/click_dup.ogg": {{ "hash": "{asset_sha1}", "size": {} }}
            }}
        }}"#,
        asset_bytes.len(),
        asset_bytes.len()
    )
    .into_bytes();
    let asset_index_sha1 = sha1_hex(&asset_index_json);

    // Sobe servidor HTTP local com rotas inicialmente vazias e depois preenchemos usando a porta real
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    drop(listener);

    let mut routes: HashMap<String, Vec<u8>> = HashMap::new();
    let base_placeholder = format!("http://{addr}");

    let version_json = format!(
        r#"{{
            "id": "1.21.4",
            "type": "release",
            "mainClass": "net.minecraft.client.main.Main",
            "assetIndex": {{
                "id": "19",
                "sha1": "{asset_index_sha1}",
                "size": {},
                "url": "{base_placeholder}/assets/19.json"
            }},
            "downloads": {{
                "client": {{
                    "sha1": "{client_sha1}",
                    "size": {},
                    "url": "{base_placeholder}/client.jar"
                }}
            }},
            "libraries": [
                {{
                    "name": "com.example:demo-lib:1.0.0",
                    "downloads": {{
                        "artifact": {{
                            "path": "com/example/demo-lib/1.0.0/demo-lib-1.0.0.jar",
                            "sha1": "{lib_sha1}",
                            "size": {},
                            "url": "{base_placeholder}/lib.jar"
                        }}
                    }}
                }}
            ]
        }}"#,
        asset_index_json.len(),
        client_bytes.len(),
        lib_bytes.len()
    )
    .into_bytes();
    let version_json_sha1 = sha1_hex(&version_json);

    let manifest_json = format!(
        r#"{{
            "latest": {{ "release": "1.21.4", "snapshot": "1.21.4" }},
            "versions": [
                {{
                    "id": "1.21.4",
                    "type": "release",
                    "url": "{base_placeholder}/1.21.4.json",
                    "time": "2024-12-03T12:00:00+00:00",
                    "releaseTime": "2024-12-03T12:00:00+00:00",
                    "sha1": "{version_json_sha1}"
                }}
            ]
        }}"#
    )
    .into_bytes();

    routes.insert("/manifest.json".to_string(), manifest_json);
    routes.insert("/1.21.4.json".to_string(), version_json);
    routes.insert("/assets/19.json".to_string(), asset_index_json);
    routes.insert("/client.jar".to_string(), client_bytes.clone());
    routes.insert("/lib.jar".to_string(), lib_bytes.clone());
    routes.insert(
        format!("/resources/{asset_prefix}/{asset_sha1}"),
        asset_bytes.clone(),
    );

    // Sobe o servidor na mesma porta ou ajusta URLs dinamicamente
    let (base_url, hits, server_handle) = spawn_mock_http_server(HashMap::new()).await;
    server_handle.abort();

    // Recria com as URLs reais do servidor recém-alocado
    let mut final_routes = HashMap::new();
    for (k, v) in routes {
        let updated = String::from_utf8(v)
            .map(|s| s.replace(&base_placeholder, &base_url).into_bytes())
            .unwrap_or_else(|e| e.into_bytes());
        final_routes.insert(k, updated);
    }
    // Recalcula sha1 do 1.21.4.json após substituir a URL base
    let vjson_updated = final_routes.get("/1.21.4.json").expect("vjson").clone();
    let vjson_new_sha1 = sha1_hex(&vjson_updated);
    let mjson_updated =
        String::from_utf8(final_routes.get("/manifest.json").expect("mjson").clone())
            .expect("utf8")
            .replace(&version_json_sha1, &vjson_new_sha1)
            .into_bytes();
    final_routes.insert("/manifest.json".to_string(), mjson_updated);

    let (real_base, real_hits, real_server) = spawn_mock_http_server(final_routes.clone()).await;
    // Ajusta mais uma vez para a porta real do servidor ativo
    real_server.abort();

    // Forma mais limpa: sobe o listener primeiro e monta o JSON já com a porta exata.
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind exact");
    let exact_addr = listener.local_addr().expect("exact addr");
    let exact_base = format!("http://{exact_addr}");

    let exact_version_json = format!(
        r#"{{
            "id": "1.21.4",
            "type": "release",
            "mainClass": "net.minecraft.client.main.Main",
            "assetIndex": {{
                "id": "19",
                "sha1": "{asset_index_sha1}",
                "size": {},
                "url": "{exact_base}/assets/19.json"
            }},
            "downloads": {{
                "client": {{
                    "sha1": "{client_sha1}",
                    "size": {},
                    "url": "{exact_base}/client.jar"
                }}
            }},
            "libraries": [
                {{
                    "name": "com.example:demo-lib:1.0.0",
                    "downloads": {{
                        "artifact": {{
                            "path": "com/example/demo-lib/1.0.0/demo-lib-1.0.0.jar",
                            "sha1": "{lib_sha1}",
                            "size": {},
                            "url": "{exact_base}/lib.jar"
                        }}
                    }}
                }}
            ]
        }}"#,
        final_routes["/assets/19.json"].len(),
        client_bytes.len(),
        lib_bytes.len()
    )
    .into_bytes();
    let exact_vjson_sha1 = sha1_hex(&exact_version_json);
    let exact_manifest_json = format!(
        r#"{{
            "latest": {{ "release": "1.21.4", "snapshot": "1.21.4" }},
            "versions": [
                {{
                    "id": "1.21.4",
                    "type": "release",
                    "url": "{exact_base}/1.21.4.json",
                    "time": "2024-12-03T12:00:00+00:00",
                    "releaseTime": "2024-12-03T12:00:00+00:00",
                    "sha1": "{exact_vjson_sha1}"
                }}
            ]
        }}"#
    )
    .into_bytes();

    let mut exact_routes: HashMap<String, Vec<u8>> = HashMap::new();
    exact_routes.insert("/manifest.json".to_string(), exact_manifest_json);
    exact_routes.insert("/1.21.4.json".to_string(), exact_version_json.clone());
    exact_routes.insert(
        "/assets/19.json".to_string(),
        final_routes["/assets/19.json"].clone(),
    );
    exact_routes.insert("/client.jar".to_string(), client_bytes.clone());
    exact_routes.insert("/lib.jar".to_string(), lib_bytes.clone());
    exact_routes.insert(
        format!("/resources/{asset_prefix}/{asset_sha1}"),
        asset_bytes.clone(),
    );

    let exact_routes = Arc::new(exact_routes);
    let exact_hits = Arc::new(AtomicUsize::new(0));
    let exact_hits_srv = Arc::clone(&exact_hits);
    let exact_server = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let routes = Arc::clone(&exact_routes);
            let hits = Arc::clone(&exact_hits_srv);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let Ok(n) = socket.read(&mut buf).await else {
                    return;
                };
                if n == 0 {
                    return;
                }
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or("/");
                hits.fetch_add(1, Ordering::Relaxed);
                if let Some(body) = routes.get(path) {
                    let header = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = socket.write_all(header.as_bytes()).await;
                    let _ = socket.write_all(body).await;
                } else {
                    let _ = socket
                        .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                }
            });
        }
    });

    let _ = (base_url, hits, real_base, real_hits);

    let client = build_http_client().expect("http");
    let manifest_service = ManifestService::with_url(
        client.clone(),
        paths.clone(),
        format!("{exact_base}/manifest.json"),
    );
    let instance_manager = InstanceManager::new(paths.clone());
    let download_manager = DownloadManager::new(client, 8);
    let installer = InstanceInstaller::new(
        paths.clone(),
        manifest_service,
        instance_manager.clone(),
        download_manager.clone(),
        8,
    )
    .with_resources_base_url(format!("{exact_base}/resources"));

    // 1. Cria e instala instância 1
    let inst1 = instance_manager
        .create_instance("Alpha", "1.21.4", VersionType::Release)
        .await
        .expect("create inst1");
    installer
        .install_instance(&inst1.id, CancellationToken::new(), |_| {})
        .await
        .expect("install inst1");

    let inst1_after = instance_manager.find_by_id(&inst1.id).await.expect("find1");
    assert_eq!(
        inst1_after.installation.status,
        InstallationStatus::Installed
    );
    assert_eq!(
        compute_sha1(&paths.version_jar_file("1.21.4"))
            .await
            .expect("sha1"),
        client_sha1
    );

    // 2. Cria e instala instância 2 da mesma versão: arquivos compartilhados devem ser reutilizados
    let hits_before_inst2 = exact_hits.load(Ordering::Relaxed);
    let inst2 = instance_manager
        .create_instance("Beta", "1.21.4", VersionType::Release)
        .await
        .expect("create inst2");
    installer
        .install_instance(&inst2.id, CancellationToken::new(), |_| {})
        .await
        .expect("install inst2");
    let hits_after_inst2 = exact_hits.load(Ordering::Relaxed);
    // Apenas o manifesto é consultado; client.jar, lib.jar, asset index e asset object são reutilizados!
    assert_eq!(hits_after_inst2 - hits_before_inst2, 1);

    // 3. Exclui instância 1 e confirma que instância 2 e arquivos compartilhados permanecem intactos
    instance_manager
        .delete_instance(&inst1.id)
        .await
        .expect("del1");
    assert!(paths.version_jar_file("1.21.4").is_file());
    assert!(instance_manager.find_by_id(&inst2.id).await.is_ok());

    // 4. Corrompe o client.jar e repara a instância 2
    tokio::fs::write(paths.version_jar_file("1.21.4"), b"corrupted")
        .await
        .expect("corrupt");

    let parsed_meta: VersionMetadata = serde_json::from_slice(&exact_version_json).expect("meta");
    let parsed_index: AssetIndex =
        serde_json::from_slice(&final_routes["/assets/19.json"]).expect("index");
    let planner = InstallationPlanner::new(paths.clone(), TargetPlatform::current())
        .with_resources_base_url(format!("{exact_base}/resources"));
    let plan = planner
        .build_plan(&parsed_meta, &parsed_index)
        .await
        .expect("plan");
    assert_eq!(plan.corrupted_count(), 1);
    assert_eq!(plan.valid_count(), 2);

    installer
        .install_instance(&inst2.id, CancellationToken::new(), |_| {})
        .await
        .expect("repair inst2");

    assert_eq!(
        verify_file(
            &paths.version_jar_file("1.21.4"),
            Some(&client_sha1),
            Some(client_bytes.len() as u64)
        )
        .await
        .expect("verify"),
        FileIntegrity::Valid
    );

    // 5. Testa deduplicação de downloads simultâneos no DownloadManager
    let dedup_dest = tmp.path().join("dedup.bin");
    let req = DownloadRequest {
        url: format!("{exact_base}/client.jar"),
        destination: dedup_dest.clone(),
        expected_sha1: Some(client_sha1.clone()),
        expected_size: Some(client_bytes.len() as u64),
    };
    let hits_before_dedup = exact_hits.load(Ordering::Relaxed);
    let cancel = CancellationToken::new();
    let (r1, r2) = tokio::join!(
        download_manager.download_file(&req, &cancel, |_| {}),
        download_manager.download_file(&req, &cancel, |_| {})
    );
    assert!(r1.is_ok() && r2.is_ok());
    assert_eq!(exact_hits.load(Ordering::Relaxed) - hits_before_dedup, 1);

    exact_server.abort();
}

#[tokio::test]
async fn catalog_images_share_a_bounded_disk_thumbnail() {
    use crab_launcher::core::mods::platform::{ModProvider, fetch_and_cache_mod_icon};
    use std::io::Cursor;

    let mut png = Cursor::new(Vec::new());
    image::DynamicImage::new_rgba8(384, 192)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let (base, hits, server) = spawn_mock_http_server(HashMap::from([
        ("/icon".into(), png.into_inner()),
        ("/over-budget".into(), vec![0; 8 * 1024 * 1024 + 1]),
    ]))
    .await;
    let cache = TempDir::new().unwrap();
    let client = reqwest::Client::new();
    let url = format!("{base}/icon");
    let requests = (0..8).map(|_| {
        fetch_and_cache_mod_icon(&client, cache.path(), ModProvider::Modrinth, "test", &url)
    });
    let paths = futures_util::future::join_all(requests).await;
    let path = paths[0].as_ref().unwrap();
    assert!(paths.iter().all(|result| result.as_ref() == Some(path)));
    assert_eq!(hits.load(Ordering::Relaxed), 1);
    assert_eq!(image::image_dimensions(path).unwrap(), (96, 48));

    let large = format!("{base}/over-budget");
    assert!(
        fetch_and_cache_mod_icon(
            &client,
            cache.path(),
            ModProvider::Modrinth,
            "large",
            &large
        )
        .await
        .is_none()
    );
    assert_eq!(
        std::fs::read_dir(cache.path().join("mod-icons"))
            .unwrap()
            .count(),
        1
    );
    server.abort();
}
