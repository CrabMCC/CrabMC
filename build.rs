fn main() {
    let catalog_path = "ui/translations/pt-BR/LC_MESSAGES/crab-launcher.po";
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

    let config = slint_build::CompilerConfiguration::new()
        .with_bundled_translations("ui/translations")
        .with_default_translation_context(slint_build::DefaultTranslationContext::None);
    slint_build::compile_with_config("ui/app.slint", config).expect("Failed to compile Slint UI");

    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=packaging/windows/crab.ico");
        let mut res = winresource::WindowsResource::new();
        res.set_icon("packaging/windows/crab.ico");
        res.set("ProductName", "Crab Launcher");
        res.set(
            "FileDescription",
            "Crab Launcher — Native Minecraft Launcher",
        );
        res.set("CompanyName", "Crab Launcher");
        res.set("LegalCopyright", "GNU General Public License v3.0");
        res.compile()
            .expect("Failed to compile Windows icon and version resources");
    }
}
