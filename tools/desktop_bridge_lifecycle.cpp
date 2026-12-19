// Run on an isolated display with Qt 6, for example
// c++ -std=c++17 -fPIC tools/desktop_bridge_lifecycle.cpp $(pkg-config --cflags --libs Qt6Widgets xcb) -o /tmp/bridge-test
// xvfb-run -a /tmp/bridge-test
// Compile the bridge in this translation unit to inspect its private registries
// without introducing a test ABI or exposing QWidget pointers to Rust.
#include "../app/native/desktop.cpp"
#include <cassert>

int main(int argc, char **argv) {
    QApplication app(argc, argv);
    crab_qt_install_app_filters();
    crab_qt_install_app_filters();
#ifdef CRAB_XCB_FRAME
    assert(!crab_qt_uses_x11_frame());
    crab_qt_apply_decorations(0xff272932, 0xffeeeeee);
    if (app.platformName() == QStringLiteral("xcb")) {
        assert(crab_qt_uses_x11_frame());
        QWidget framed;
        framed.setWindowFlag(Qt::FramelessWindowHint);
        framed.setWindowTitle(QStringLiteral("CrabMC"));
        framed.resize(480, 240);
        framed.show();
        app.processEvents();
        auto *title = framed.findChild<QWidget *>("crab-launcher-title");
        assert(title && title->height() == 30 && title->width() == framed.width());
        assert(!framed.mask().isEmpty());
        framed.showMaximized();
        assert(framed.mask().isEmpty());
        framed.showNormal();
        assert(!framed.mask().isEmpty());
        framed.hide();
        framed.show();
        assert(framed.findChildren<QWidget *>("crab-launcher-title").size() == 1);
    }
#endif
    {
        QWidget owner;
        track_widget(1, &owner);
        QPixmap logo(256, 256);
        logo.fill(Qt::red);
        owner.setWindowIcon(QIcon(logo));
        owner.show();
        assert(QApplication::windowIcon().cacheKey() == owner.windowIcon().cacheKey());

        // Reuse the same stack addresses to catch stale popup state on reopen.
        for (int cycle = 0; cycle < 40; ++cycle) {
            {
                QWidget dialog;
                track_widget(2, &dialog);
                track_widget(2, &dialog);
                const bool owned = crab_qt_set_window_owner(2, 1, true);
                const bool modal = crab_qt_set_window_modality(2, 1);
                assert(owned && modal);
                dialog.show();
                assert(dialog.windowIcon().cacheKey() == owner.windowIcon().cacheKey());
                assert(dialog.windowModality() == Qt::WindowModal);
                assert(dialog.windowHandle()->transientParent() == owner.windowHandle());
                QWidget menu(&dialog, Qt::Popup);
                QWidget submenu(&menu, Qt::Popup);
                QWidget tip(&dialog, Qt::ToolTip);
                menu.show();
                submenu.show();
                tip.show();
                app.processEvents();
                tip.hide();
                submenu.hide();
                menu.hide();
                dialog.hide();
            }
            app.processEvents();
            assert(g_windows.size() == 1 && g_known_widgets.size() == 1);
            assert(g_observed_widgets.size() == 1 && g_owners.isEmpty());
            assert(g_visible_popups.isEmpty() && g_pending_popup_reshow.isEmpty());
            assert(g_just_hid_popups.isEmpty());
        }
    }
    app.processEvents();
    assert(g_windows.isEmpty() && g_observed_widgets.isEmpty() && g_known_widgets.isEmpty());
    assert(g_pointer_pos.isEmpty() && g_blocked_windows.isEmpty() && g_center_on_show.isEmpty());
}
