use crab_launcher::core::components::model::ModloaderKind;
use crab_launcher::core::mods::platform::{
    InstalledModRecord, ModIndex, ModProvider, ModSortBy, export_mods_list_markdown,
    fetch_and_cache_mod_icon, fetch_modrinth_project_details, fetch_modrinth_versions,
    render_markdown_plain, search_curseforge, search_modrinth,
};
use crab_launcher::core::resources::worlds::list_worlds;
use std::collections::HashSet;

#[test]
fn mod_index_persistence_installed_detection_and_markdown_export() {
    let tmp = tempfile::tempdir().unwrap();
    let mods_dir = tmp.path().join("mods");

    let mut idx = ModIndex::load(&mods_dir);
    assert!(idx.mods.is_empty());

    idx.upsert(InstalledModRecord {
        provider: ModProvider::Modrinth,
        project_id: "AANobbMI".into(),
        version_id: "v1".into(),
        version_number: "0.6.0".into(),
        file_name: "sodium-fabric-0.6.0.jar".into(),
        title: "Sodium".into(),
        homepage_url: "https://modrinth.com/mod/sodium".into(),
        author: "jellysquid3".into(),
        description: "Modern rendering engine for Minecraft.".into(),
        sha1: Some("deadbeef".into()),
        installed_at: chrono::Utc::now(),
    });
    idx.save(&mods_dir).unwrap();

    let reloaded = ModIndex::load(&mods_dir);
    assert_eq!(reloaded.mods.len(), 1);
    assert!(
        reloaded
            .installed_project_ids(ModProvider::Modrinth)
            .contains("AANobbMI")
    );
    assert_eq!(
        reloaded
            .find_by_file("sodium-fabric-0.6.0.jar.disabled")
            .map(|r| r.title.as_str()),
        Some("Sodium")
    );

    let md = export_mods_list_markdown(
        "My Survival",
        &[("Sodium".into(), "0.6.0".into(), "Modrinth".into(), true)],
    );
    assert!(md.contains("# Installed Mods — My Survival"));
    assert!(md.contains("| Enabled | Sodium | 0.6.0 | Modrinth |"));
}

#[tokio::test]
async fn live_modrinth_api_search_and_versions_work_with_mc_and_loader_filters() {
    let client = reqwest::Client::new();
    let hits = search_modrinth(
        &client,
        "sodium",
        "1.21.4",
        Some(ModloaderKind::Fabric),
        ModSortBy::Relevance,
        &HashSet::new(),
    )
    .await
    .expect("Modrinth v2 search must succeed");

    assert!(
        !hits.is_empty(),
        "Modrinth search should return hits for sodium"
    );
    let first = &hits[0];
    assert_eq!(first.provider, ModProvider::Modrinth);
    assert!(first.homepage_url.starts_with("https://modrinth.com/mod/"));

    let versions = fetch_modrinth_versions(
        &client,
        &first.project_id,
        "1.21.4",
        Some(ModloaderKind::Fabric),
    )
    .await
    .expect("Modrinth v2 version fetch must succeed");
    assert!(
        !versions.is_empty(),
        "Modrinth should return compatible 1.21.4 Fabric versions"
    );
    assert!(versions[0].download_url.starts_with("https://"));
}

#[tokio::test]
async fn curseforge_requires_env_api_key_without_hardcoded_secrets() {
    if std::env::var("CRAB_CURSEFORGE_API_KEY").is_err() {
        let client = reqwest::Client::new();
        let res = search_curseforge(
            &client,
            "jei",
            "1.21.4",
            Some(ModloaderKind::NeoForge),
            ModSortBy::Relevance,
            &HashSet::new(),
        )
        .await;
        assert!(res.is_err());
        assert!(
            res.unwrap_err()
                .to_string()
                .contains("CURSEFORGE_API_KEY")
        );
    }
}

#[test]
fn mods_tab_redesign_and_download_mods_window_ui_assets_exist() {
    assert!(std::path::Path::new("resources/icons/providers/modrinth.svg").is_file());
    assert!(std::path::Path::new("resources/icons/providers/curseforge.svg").is_file());

    let edit_slint = std::fs::read_to_string("ui/views/instances/edit-instance-window.slint").unwrap();
    for required in [
        "text: @tr(\"Enable\");",
        "text: @tr(\"Icon\");",
        "text: @tr(\"Name\");",
        "text: @tr(\"Version\");",
        "text: @tr(\"Last Modified\");",
        "text: @tr(\"Provider\");",
        "text: @tr(\"Download Mods\");",
        "text: @tr(\"Check for Updates\");",
        "text: @tr(\"Change Version\");",
        "text: @tr(\"Add File\");",
        "text: @tr(\"Remove\");",
        "text: @tr(\"Enable / Disable\");",
        "text: @tr(\"View Homepage\");",
        "text: @tr(\"Export List\");",
        "text: @tr(\"Open Mods Folder\");",
        "text: @tr(\"Open Configs Folder\");",
        "placeholder: @tr(\"Search installed mods...\");",
    ] {
        assert!(
            edit_slint.contains(required),
            "EditInstanceWindow Mods tab missing: {required}"
        );
    }

    let dm_slint = std::fs::read_to_string("ui/views/mods/download-mods-window.slint").unwrap();
    for required in [
        "label: \"Modrinth\";",
        "resources/icons/providers/modrinth.svg",
        "Review and confirm",
        "Sort by Relevance",
        "Version selected:",
    ] {
        assert!(
            dm_slint.contains(required),
            "DownloadModsWindow missing: {required}"
        );
    }
    let rm_slint = std::fs::read_to_string("ui/views/mods/review-mods-window.slint").unwrap();
    assert!(
        rm_slint.contains("Confirm & Download"),
        "ReviewModsWindow missing: Confirm & Download"
    );
}

#[tokio::test]
async fn live_modrinth_project_details_and_icon_cache_work() {
    let client = reqwest::Client::new();
    let details = fetch_modrinth_project_details(&client, "YL57xq9U") // Iris Shaders
        .await
        .expect("Modrinth project details must load");
    assert!(!details.body_markdown.is_empty());
    let plain = render_markdown_plain(&details.body_markdown);
    assert!(!plain.is_empty());

    let tmp = tempfile::tempdir().unwrap();
    let hits = search_modrinth(
        &client,
        "iris",
        "1.21.4",
        Some(ModloaderKind::Fabric),
        ModSortBy::Relevance,
        &HashSet::new(),
    )
    .await
    .unwrap();
    let icon_url = hits[0].icon_url.as_deref().expect("iris has icon_url");
    let cached = fetch_and_cache_mod_icon(
        &client,
        tmp.path(),
        ModProvider::Modrinth,
        &hits[0].project_id,
        icon_url,
    )
    .await
    .expect("icon must download and cache");
    assert!(cached.is_file());
    assert!(std::fs::metadata(&cached).unwrap().len() > 100);
}

#[test]
fn real_survival_instance_world_is_detected_from_game_dir() {
    let real_mc_dir =
        std::path::PathBuf::from("/home/vg__cdr/.local/share/crab/instances/Survival/.minecraft");
    if real_mc_dir.join("saves").is_dir() {
        let worlds = list_worlds(&real_mc_dir);
        assert!(
            !worlds.is_empty(),
            "Real Survival instance must detect existing worlds in saves/"
        );
        assert!(
            worlds.iter().any(|w| w.folder_name == "teste"),
            "Real Survival world 'teste' must be parsed from level.dat"
        );
    }
}

#[test]
fn rich_description_parses_cloth_config_and_iris_markdown_and_sanitizes_scripts() {
    use crab_launcher::core::mods::rich_text::{RichBlock, parse_rich_description};

    let cloth_md = r#"
[<img src="https://i.imgur.com/ZEORx0F.png" alt="" width="225"/>](https://discord.gg/Vs9AVkxjYY)
<script>alert('xss')</script>
Cloth Config API is a config screen api.
### Developers Wiki
[https://shedaniel.gitbook.io/cloth-config/](https://shedaniel.gitbook.io/cloth-config/)
---
"#;
    let blocks = parse_rich_description(cloth_md);
    assert!(blocks.iter().any(|b| matches!(
        b,
        RichBlock::Image {
            image_url,
            link_url: Some(_),
            ..
        } if image_url.contains("ZEORx0F.png")
    )));
    assert!(blocks.iter().any(|b| matches!(
        b,
        RichBlock::Link { url, .. } if url.contains("shedaniel.gitbook.io")
    )));
    assert!(blocks.iter().any(|b| matches!(b, RichBlock::Separator)));
    assert!(
        !format!("{blocks:?}").contains("alert('xss')"),
        "script tags must be sanitized"
    );
}

#[test]
fn verified_installed_ids_ignores_missing_jar_files() {
    let tmp = tempfile::tempdir().unwrap();
    let mods_dir = tmp.path().join("mods");
    std::fs::create_dir_all(&mods_dir).unwrap();

    let mut idx = ModIndex::load(&mods_dir);
    idx.upsert(InstalledModRecord {
        provider: ModProvider::Modrinth,
        project_id: "stale_id".into(),
        version_id: "v1".into(),
        version_number: "1.0".into(),
        file_name: "deleted-mod.jar".into(),
        title: "Deleted".into(),
        homepage_url: String::new(),
        author: String::new(),
        description: String::new(),
        sha1: None,
        installed_at: chrono::Utc::now(),
    });
    idx.save(&mods_dir).unwrap();

    let verified =
        ModIndex::load(&mods_dir).installed_project_ids_verified(&mods_dir, ModProvider::Modrinth);
    assert!(
        !verified.contains("stale_id"),
        "Deleted .jar must NOT be reported as [installed]"
    );
}
