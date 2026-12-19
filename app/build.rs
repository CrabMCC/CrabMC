fn main() {
    println!("cargo:rerun-if-env-changed=CURSEFORGE_API_KEY");
    println!("cargo:rerun-if-env-changed=CRAB_RELEASE_CHANNEL");
    // Emit UTC build date (YYYY-MM-DD) for the About CrabMC dialog.
    let build_date = chrono_free_utc_date();
    println!("cargo:rustc-env=CRAB_BUILD_DATE={build_date}");
    let release_channel = std::env::var("CRAB_RELEASE_CHANNEL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Pre-release".to_string());
    println!("cargo:rustc-env=CRAB_RELEASE_CHANNEL={release_channel}");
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
    compile_native_desktop_bridge();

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
        res.set("FileDescription", "CrabMC");
        res.set("InternalName", "CrabMC");
        res.set("OriginalFilename", "CrabMC.exe");
        res.set("CompanyName", "CrabMC");
        res.set("LegalCopyright", "GNU General Public License v3.0");
        res.compile()
            .expect("Failed to compile Windows icon and version resources");
    }
}

fn chrono_free_utc_date() -> String {
    // Howard Hinnant's civil_from_days algorithm (zero extra build-dependencies).
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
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
                format!("{maj}.{min:02}_{pat:02}")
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

fn compile_native_desktop_bridge() {
    println!("cargo:rustc-check-cfg=cfg(crab_no_qt_bridge)");
    println!("cargo:rerun-if-changed=native/desktop.h");
    println!("cargo:rerun-if-changed=native/desktop.cpp");
    println!("cargo:rerun-if-changed=native/linux_frame.h");
    println!("cargo:rerun-if-env-changed=SLINT_NO_QT");
    println!("cargo:rerun-if-env-changed=CRAB_REQUIRE_QT");
    println!("cargo:rerun-if-env-changed=QMAKE");
    println!("cargo:rerun-if-env-changed=QT_INCLUDE_PATH");
    println!("cargo:rerun-if-env-changed=QT_LIBRARY_PATH");
    println!("cargo:rerun-if-env-changed=PATH");

    let backend_qt_enabled = std::env::var_os("CARGO_FEATURE_BACKEND_QT").is_some();
    if !backend_qt_enabled || std::env::var_os("SLINT_NO_QT").is_some() {
        println!("cargo:rustc-cfg=crab_no_qt_bridge");
        return;
    }

    let require_qt = std::env::var("CRAB_REQUIRE_QT")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    let Some((qt_version, include_root, lib_root)) = discover_qt6_installation() else {
        let hint = if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
            "On Windows, install a 64-bit MSVC Qt 6 kit (msvc*_64) and run `. .\\tools\\windows-qt-env.ps1` \
             (or set QMAKE=C:\\path\\to\\qmake.exe)."
        } else {
            "Install Qt 6 development packages (or set QMAKE=/path/to/qmake6). \
             To build without Qt, set SLINT_NO_QT=1."
        };
        if require_qt {
            panic!("CRAB_REQUIRE_QT is enabled, but Qt 6 was not found. {hint}");
        }
        println!("cargo:rustc-cfg=crab_no_qt_bridge");
        println!(
            "cargo:warning=Native Qt desktop bridge disabled because Qt 6 was not found. {hint}"
        );
        return;
    };

    if !qt_version.starts_with("6.") {
        if require_qt {
            panic!(
                "CRAB_REQUIRE_QT is enabled, but detected Qt {qt_version} is unsupported (requires Qt 6.x)."
            );
        }
        println!("cargo:rustc-cfg=crab_no_qt_bridge");
        println!(
            "cargo:warning=Native Qt desktop bridge requires Qt 6.x (found {qt_version}); disabling bridge."
        );
        return;
    }

    let mut build = cc::Build::new();
    build
        .cpp(true)
        .std("c++17")
        .include(&include_root)
        .include(include_root.join("QtCore"))
        .include(include_root.join("QtGui"))
        .include(include_root.join("QtWidgets"))
        .file("native/desktop.cpp");

    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_env == "msvc" {
        build.flag("/Zc:__cplusplus").flag("/permissive-");
    } else {
        build.flag_if_supported("-fPIC");
    }

    build.compile("crab_desktop_bridge");

    println!("cargo:rustc-link-search=native={}", lib_root.display());
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo:rustc-link-lib=xcb");
    }
    println!("cargo:rustc-link-lib=Qt6Widgets");
    println!("cargo:rustc-link-lib=Qt6Gui");
    println!("cargo:rustc-link-lib=Qt6Core");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rustc-link-lib=user32");
    }
}

fn discover_qt6_installation() -> Option<(String, std::path::PathBuf, std::path::PathBuf)> {
    let mut candidates: Vec<String> = Vec::new();
    if let Ok(qmake) = std::env::var("QMAKE") {
        if !qmake.trim().is_empty() {
            candidates.push(qmake);
        }
    }
    candidates.push("qmake6".to_string());
    candidates.push("qmake".to_string());

    for bin in candidates {
        let Some(version) = query_qmake(&bin, "QT_VERSION") else {
            continue;
        };
        let Some(headers) = query_qmake(&bin, "QT_INSTALL_HEADERS") else {
            continue;
        };
        let Some(libs) = query_qmake(&bin, "QT_INSTALL_LIBS") else {
            continue;
        };
        let headers_path = std::path::PathBuf::from(headers);
        let libs_path = std::path::PathBuf::from(libs);
        if headers_path.is_dir() && libs_path.is_dir() {
            return Some((version, headers_path, libs_path));
        }
    }
    None
}

fn query_qmake(bin: &str, prop: &str) -> Option<String> {
    let out = std::process::Command::new(bin)
        .args(["-query", prop])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8(out.stdout).ok()?;
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}
