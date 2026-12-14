fn main() {
    println!("cargo:rerun-if-env-changed=CURSEFORGE_API_KEY");
    let catalog_path = "i18n/pt-BR/LC_MESSAGES/crabmc.po";
    println!("cargo:rerun-if-changed={catalog_path}");
    let catalog = rspolib::pofile(catalog_path).expect("Failed to read pt-BR catalog");
    let mut entries = catalog.translated_entries();
    entries.sort_unstable_by(|left, right| left.msgid.cmp(&right.msgid));
    let mut translations = String::from("&[\n");
    for entry in entries.into_iter().filter(|entry| entry.msgctxt.is_none()) {
        if let Some(text) = &entry.msgstr {
            use std::fmt::Write;
            writeln!(translations, "    ({:?}, {:?}),", entry.msgid, text).unwrap();
        }
    }
    translations.push_str("]\n");
    let out_dir = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    std::fs::write(out_dir.join("translations_pt_br.rs"), translations)
        .expect("Failed to bundle pt-BR catalog for Rust");

    bundle_instance_icons(&out_dir);
    bundle_tweak_agents(&out_dir);

    // Slint decodes embedded PNGs at source resolution, including when
    // constructing the loader choices in a newly opened Add Instance.
    let badges = out_dir.join("loader-badges");
    std::fs::create_dir_all(&badges).expect("Failed to create loader badge directory");
    for name in ["quilt.png", "neoforge.png"] {
        let source = format!("resources/icons/modloaders/{name}");
        println!("cargo:rerun-if-changed={source}");
        image::open(&source)
            .expect("Failed to decode loader badge")
            .resize(96, 96, image::imageops::FilterType::Lanczos3)
            .save(badges.join(name))
            .expect("Failed to encode loader badge");
    }

    let config = slint_build::CompilerConfiguration::new()
        .with_library_paths(std::collections::HashMap::from([(
            "loader-badges".into(),
            badges,
        )]))
        .with_bundled_translations("i18n")
        .with_default_translation_context(slint_build::DefaultTranslationContext::None);
    slint_build::compile_with_config("ui/slint-project.json", config)
        .expect("Failed to compile Slint UI");
    make_crab_tooltip_passive(&out_dir.join("app.rs"));

    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=../package/windows/crab.ico");
        let pkg_ver = env!("CARGO_PKG_VERSION");
        let display_ver = format_calver_from_semver(pkg_ver);
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../package/windows/crab.ico");
        res.set("ProductName", "CrabMC");
        res.set("ProductVersion", &display_ver);
        res.set("FileVersion", &display_ver);
        res.set("FileDescription", "CrabMC — Native Minecraft Launcher");
        res.set("CompanyName", "CrabMC");
        res.set("LegalCopyright", "GNU General Public License v3.0");
        res.compile()
            .expect("Failed to compile Windows icon and version resources");
    }
}

#[cfg(windows)]
fn format_calver_from_semver(semver: &str) -> String {
    let mut parts = semver.split('.');
    if let (Some(maj), Some(min), Some(pat)) = (
        parts.next().and_then(|s| s.parse::<u64>().ok()),
        parts.next().and_then(|s| s.parse::<u64>().ok()),
        parts.next().and_then(|s| s.parse::<u64>().ok()),
    ) {
        if maj >= 26 {
            return if pat == 0 {
                format!("{maj}.{min:02}")
            } else {
                format!("{maj}.{min:02}.{pat}")
            };
        }
    }
    semver.to_string()
}

/// Slint 1.19.1 only exposes ToolTip to its built-in, pointer-positioned tooltips.
/// Keep CrabTooltip's anchor and delay while using the same passive runtime kind.
fn make_crab_tooltip_passive(path: &std::path::Path) {
    const START: &str = "let globals = if let Some (popup_window_adapter)";
    const CONSTRUCTOR: &str = "let popup_instance = InnerCrabTooltip_";
    const KIND: &str = "sp :: WindowKind :: Popup";
    let generated = std::fs::read_to_string(path).expect("Read generated Slint UI");
    let mut result = String::with_capacity(generated.len());
    let mut count = 0;
    for section in generated.split_inclusive(START) {
        if let Some(constructor) = section.find(CONSTRUCTOR) {
            let show = constructor
                + section[constructor..]
                    .find("let popup_id = window . show_popup")
                    .expect("Find generated CrabTooltip show call");
            let end = show
                + section[show..]
                    .find("sp :: Box")
                    .expect("Find generated CrabTooltip close callback");
            let popup = &section[..end];
            assert_eq!(
                popup.matches(KIND).count(),
                2,
                "Slint popup code generation changed"
            );
            result.push_str(&popup.replace(KIND, "sp :: WindowKind :: ToolTip"));
            result.push_str(&section[end..]);
            count += 1;
        } else {
            result.push_str(section);
        }
    }
    assert!(count > 0, "No generated CrabTooltip popup found");
    std::fs::write(path, result).expect("Write generated Slint tooltip adapter");
}

fn bundle_instance_icons(out_dir: &std::path::Path) {
    use std::fmt::Write;
    let dir = "resources/icons/instances";
    println!("cargo:rerun-if-changed={dir}");
    let mut paths = std::fs::read_dir(dir)
        .expect("Failed to read built-in instance icons")
        .map(|entry| entry.expect("Failed to read icon entry").path())
        .filter(|path| path.is_file())
        .collect::<Vec<_>>();
    paths.sort_unstable();
    let mut catalog = String::from("&[\n");
    for path in paths {
        let Some(format) = path.extension().and_then(|ext| ext.to_str()) else {
            continue;
        };
        let format = format.to_ascii_lowercase();
        if !matches!(format.as_str(), "png" | "svg" | "webp" | "jpg" | "jpeg") {
            continue;
        }
        let filename = path
            .file_name()
            .and_then(|name| name.to_str())
            .expect("Instance icon names must be UTF-8");
        let label = path
            .file_stem()
            .and_then(|name| name.to_str())
            .unwrap_or(filename);
        let absolute = path
            .canonicalize()
            .expect("Failed to resolve instance icon path");
        println!("cargo:rerun-if-changed={}", path.display());
        writeln!(
            catalog,
            "    ({:?}, {:?}, {:?}, include_bytes!({:?})),",
            format!("builtin:{filename}"),
            label,
            format,
            absolute
        )
        .unwrap();
    }
    catalog.push_str("]\n");
    std::fs::write(out_dir.join("instance_icons.rs"), catalog)
        .expect("Failed to bundle instance icons");
}

fn bundle_tweak_agents(out_dir: &std::path::Path) {
    bundle_single_agent(
        out_dir,
        "legacy_fix_agent.rs",
        "BUNDLED_LEGACY_FIX_JAR",
        &[
            "resources/legacy-fix/crab-legacy-fix.jar",
            "patches/legacy-fix/build/libs/crab-legacy-fix.jar",
        ],
    );
    bundle_single_agent(
        out_dir,
        "local_skins_agent.rs",
        "BUNDLED_LOCAL_SKINS_JAR",
        &[
            "resources/local-skins/crab-local-skins.jar",
            "patches/local-skins/build/libs/crab-local-skins.jar",
        ],
    );
}

fn bundle_single_agent(
    out_dir: &std::path::Path,
    out_file: &str,
    const_name: &str,
    candidates: &[&str],
) {
    for candidate in candidates {
        println!("cargo:rerun-if-changed={candidate}");
    }
    let found = candidates
        .iter()
        .map(std::path::Path::new)
        .find(|path| path.is_file());
    let contents = if let Some(jar) = found {
        let absolute = jar
            .canonicalize()
            .expect("Failed to resolve tweak agent JAR path");
        format!(
            "pub const {const_name}: Option<&[u8]> = Some(include_bytes!({:?}));\n",
            absolute
        )
    } else {
        format!("pub const {const_name}: Option<&[u8]> = None;\n")
    };
    std::fs::write(out_dir.join(out_file), contents)
        .expect("Failed to write bundled tweak agent descriptor");
}
