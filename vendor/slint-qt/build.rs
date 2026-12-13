// Copyright © SixtyFPS GmbH <info@slint.dev>
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

// cSpell: ignore listviewitem stylemetrics cdtor QTBUG

#[cfg(feature = "enable")]
fn main() {
    println!("cargo:rustc-check-cfg=cfg(no_qt)");
    println!("cargo:rustc-check-cfg=cfg(slint_nightly_test)");

    println!("cargo:rerun-if-env-changed=SLINT_NO_QT");
    println!("cargo:rerun-if-env-changed=CRAB_REQUIRE_QT");
    println!("cargo:rerun-if-env-changed=QMAKE");
    println!("cargo:rerun-if-env-changed=QT_INCLUDE_PATH");
    println!("cargo:rerun-if-env-changed=QT_LIBRARY_PATH");
    println!("cargo:rerun-if-env-changed=PATH");
    if std::env::var("TARGET").is_ok_and(|t| t.starts_with("wasm"))
        || std::env::var("SLINT_NO_QT").is_ok()
    {
        println!("cargo:rustc-cfg=no_qt");
        return;
    }
    let require_qt = std::env::var("CRAB_REQUIRE_QT")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    if std::env::var("DEP_QT_FOUND").unwrap() != "1" {
        let err_msg = std::env::var("DEP_QT_ERROR_MESSAGE").unwrap_or_default();
        let hint = if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
            "On Windows, install a 64-bit MSVC Qt 6 kit (msvc*_64) and run `. .\\tools\\windows-qt-env.ps1` \
             (or set QMAKE=C:\\path\\to\\qmake.exe). Note: qttypes does not watch PATH changes, so setting QMAKE \
             is required to invalidate a cached failed detection without `cargo clean`."
        } else {
            "Install Qt 6 development packages (or set QMAKE=/path/to/qmake6). \
             To build without Qt, set SLINT_NO_QT=1."
        };
        if require_qt {
            panic!(
                "CRAB_REQUIRE_QT is enabled, but Qt was not found by qttypes.\n\
                 qttypes error: {err_msg}\n\
                 Hint: {hint}"
            );
        }
        println!("cargo:rustc-cfg=no_qt");
        println!(
            "cargo:warning=Could not find a Qt installation. The Qt backend will not be functional. {hint}"
        );
        println!("cargo:warning=    {err_msg}");
        return;
    }
    let qt_version = std::env::var("DEP_QT_VERSION").unwrap();
    if !qt_version.starts_with("5.15") && !qt_version.starts_with("6.") {
        if require_qt {
            panic!(
                "CRAB_REQUIRE_QT is enabled, but detected Qt {qt_version} is unsupported (requires Qt 5.15+ or 6.x)."
            );
        }
        println!("cargo:rustc-cfg=no_qt");
        println!(
            "cargo:warning=Qt {qt_version} is not supported, you need at least Qt 5.15. The Qt backend will not be functional. \
             See https://github.com/slint-ui/slint/blob/master/docs/install_qt.md for more info"
        );
        return;
    }

    let mut config = cpp_build::Config::new();
    for f in std::env::var("DEP_QT_COMPILE_FLAGS").unwrap().split_terminator(';') {
        config.flag(f);
    }
    config.flag_if_supported("-std=c++17");
    config.flag_if_supported("/std:c++17");
    // Workaround QTBUG-123153
    config.flag_if_supported("-Wno-template-id-cdtor");
    // On some systems, the header GL/gl.h (included by some Qt headers) is not
    // in the compilers default include path, which makes the build fail due to
    // this header not being found. As we don't need OpenGL, we explicitly
    // disable it with this define. See issue #10989.
    config.define("QT_NO_OPENGL", None);
    config.include(std::env::var("DEP_QT_INCLUDE_PATH").unwrap()).build("lib.rs");

    println!("cargo:rerun-if-changed=lib.rs");
    println!("cargo:rerun-if-changed=qt_accessible.rs");
    println!("cargo:rerun-if-changed=qt_widgets.rs");
    println!("cargo:rerun-if-changed=qt_widgets/button.rs");
    println!("cargo:rerun-if-changed=qt_widgets/checkbox.rs");
    println!("cargo:rerun-if-changed=qt_widgets/combobox.rs");
    println!("cargo:rerun-if-changed=qt_widgets/groupbox.rs");
    println!("cargo:rerun-if-changed=qt_widgets/lineedit.rs");
    println!("cargo:rerun-if-changed=qt_widgets/listviewitem.rs");
    println!("cargo:rerun-if-changed=qt_widgets/scrollview.rs");
    println!("cargo:rerun-if-changed=qt_widgets/slider.rs");
    println!("cargo:rerun-if-changed=qt_widgets/progress_indicator.rs");
    println!("cargo:rerun-if-changed=qt_widgets/spinbox.rs");
    println!("cargo:rerun-if-changed=qt_widgets/stylemetrics.rs");
    println!("cargo:rerun-if-changed=qt_widgets/palette.rs");
    println!("cargo:rerun-if-changed=qt_widgets/tabwidget.rs");
    println!("cargo:rerun-if-changed=qt_widgets/tableheadersection.rs");
    println!("cargo:rerun-if-changed=qt_window.rs");
    println!("cargo:SUPPORTS_NATIVE_STYLE=1");
}

#[cfg(not(feature = "enable"))]
fn main() {
    println!("cargo:rustc-cfg=no_qt");
    println!("cargo:rustc-check-cfg=cfg(no_qt)");
    println!("cargo:rustc-check-cfg=cfg(slint_nightly_test)");
    return;
}
