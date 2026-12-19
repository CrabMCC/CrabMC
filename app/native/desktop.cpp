#include "desktop.h"

#include <QtCore/QBasicTimer>
#include <QtCore/QBuffer>
#include <QtCore/QByteArray>
#include <QtCore/QCoreApplication>
#include <QtCore/QElapsedTimer>
#include <QtCore/QEvent>
#include <QtCore/QHash>
#include <QtCore/QObject>
#include <QtCore/QPointer>
#include <QtCore/QSet>
#include <QtCore/QSize>
#include <QtCore/QTimer>
#include <QtCore/QtGlobal>
#include <QtGui/QCursor>
#include <QtGui/QGuiApplication>
#include <QtGui/QIcon>
#include <QtGui/QImage>
#include <QtGui/QImageReader>
#include <QtGui/QKeyEvent>
#include <QtGui/QMouseEvent>
#include <QtGui/QPixmap>
#include <QtGui/QScreen>
#include <QtGui/QWheelEvent>
#include <QtGui/QWindow>
#include <QtWidgets/QApplication>
#include <QtWidgets/QStyle>
#include <QtWidgets/QWidget>

#include <cmath>
#include <cstdlib>
#include <cstring>

#ifdef _WIN32
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#endif

#ifdef Q_OS_LINUX
#include "linux_frame.h"
#endif

namespace {

// ---------------------------------------------------------------------------
// Pixel buffer helper (tightly packed RGBA8, freed via crab_qt_free_buffer)
// ---------------------------------------------------------------------------

uint8_t *pack_rgba8_image(const QImage &src, int *out_width, int *out_height) {
    if (src.isNull() || src.width() <= 0 || src.height() <= 0) {
        return nullptr;
    }
    const QImage rgba = src.format() == QImage::Format_RGBA8888
        ? src
        : src.convertToFormat(QImage::Format_RGBA8888);
    const int w = rgba.width();
    const int h = rgba.height();
    const size_t row_bytes = static_cast<size_t>(w) * 4;
    const size_t total_bytes = row_bytes * static_cast<size_t>(h);
    auto *buf = static_cast<uint8_t *>(std::malloc(total_bytes));
    if (!buf) {
        return nullptr;
    }
    for (int y = 0; y < h; ++y) {
        std::memcpy(buf + static_cast<size_t>(y) * row_bytes, rgba.constScanLine(y), row_bytes);
    }
    if (out_width) {
        *out_width = w;
    }
    if (out_height) {
        *out_height = h;
    }
    return buf;
}

// ---------------------------------------------------------------------------
// Safe QWidget registry (QPointer-backed, auto-cleaned on QObject::destroyed)
// ---------------------------------------------------------------------------

QHash<uint64_t, QPointer<QWidget>> g_windows;
QSet<const QWidget *> g_known_widgets;
QHash<const QWidget *, QPointer<QWidget>> g_owners;
QSet<const QWidget *> g_center_on_show;
QHash<const QWidget *, QPoint> g_pointer_pos;
QSet<const QWidget *> g_blocked_windows;
QSet<const QWidget *> g_observed_widgets;
// Tracks native Qt::Popup / Qt::ToolTip visibility so we can detect when
// upstream `i-slint-backend-qt`'s `update_window_properties()` calls
// `setWindowFlag(Qt::FramelessWindowHint, false)` on an already-visible popup
// (which internally calls `setParent()` -> hides the widget) and immediately
// restore frameless flags + re-show it without affecting intentional hides.
QSet<const QWidget *> g_visible_popups;
QSet<const QWidget *> g_just_hid_popups;
QSet<const QWidget *> g_pending_popup_reshow;
bool g_app_filters_installed = false;

bool is_popup_or_tooltip(const QWidget *w) {
    if (!w) {
        return false;
    }
    const Qt::WindowType t = w->windowType();
    return t == Qt::Popup || t == Qt::ToolTip;
}

bool is_wayland_platform() {
    return QGuiApplication::platformName().startsWith(QStringLiteral("wayland"));
}

void observe_widget_destruction(QWidget *widget) {
    if (!widget || !qApp || g_observed_widgets.contains(widget)) {
        return;
    }
    g_observed_widgets.insert(widget);
    QObject::connect(widget, &QObject::destroyed, qApp, [widget]() {
        g_observed_widgets.remove(widget);
        g_pointer_pos.remove(widget);
        g_blocked_windows.remove(widget);
        g_visible_popups.remove(widget);
        g_just_hid_popups.remove(widget);
        g_pending_popup_reshow.remove(widget);
    });
}

void track_widget(uint64_t id, QWidget *widget) {
    if (!widget || id == 0) {
        return;
    }
    g_windows.insert(id, QPointer<QWidget>(widget));
    observe_widget_destruction(widget);
    if (!g_known_widgets.contains(widget)) {
        g_known_widgets.insert(widget);
        QObject::connect(widget, &QObject::destroyed, qApp, [id, widget]() {
            g_known_widgets.remove(widget);
            g_owners.remove(widget);
            g_center_on_show.remove(widget);
            auto it = g_windows.find(id);
            if (it != g_windows.end() && (it->isNull() || it->data() == widget)) {
                g_windows.erase(it);
            }
        });
    }
}

QWidget *resolve_window(uint64_t id, bool expect_visible) {
    if (!qApp || id == 0) {
        return nullptr;
    }
    if (auto it = g_windows.find(id); it != g_windows.end()) {
        if (QWidget *existing = it->data()) {
            return existing;
        }
        g_windows.erase(it);
    }

    const QWidgetList all = QApplication::topLevelWidgets();

    // 1. Prefer an unregistered top-level non-popup widget matching visibility.
    QWidget *candidate = nullptr;
    for (int i = all.size() - 1; i >= 0; --i) {
        QWidget *w = all.at(i);
        if (!w || w->parentWidget() || is_popup_or_tooltip(w)) {
            continue;
        }
        if (g_known_widgets.contains(w)) {
            continue;
        }
        if (w->isVisible() == expect_visible) {
            candidate = w;
            break;
        }
        if (!candidate) {
            candidate = w;
        }
    }

    // 2. If expecting a visible owner and all widgets are already known, check activeWindow.
    if (!candidate && expect_visible) {
        if (QWidget *active = QApplication::activeWindow()) {
            if (!active->parentWidget() && !is_popup_or_tooltip(active)) {
                candidate = active;
            }
        }
    }

    if (candidate) {
        track_widget(id, candidate);
    }
    return candidate;
}

// Rebinds only QWindow::setTransientParent without touching window flags.
// Safe to call inside QEvent::Polish / QEvent::Show / QEvent::WinIdChange.
void rebind_transient_parent_only(QWidget *child, QWidget *owner) {
    if (!child || child->parentWidget() || is_popup_or_tooltip(child)) {
        return;
    }
    if (owner) {
        (void)owner->winId();
        (void)child->winId();
        if (QWindow *child_win = child->windowHandle()) {
            if (QWindow *owner_win = owner->windowHandle()) {
                if (child_win->transientParent() != owner_win) {
                    child_win->setTransientParent(owner_win);
                }
            }
        }
    } else if (QWindow *child_win = child->windowHandle()) {
        if (child_win->transientParent() != nullptr) {
            child_win->setTransientParent(nullptr);
        }
    }
}

// Applies full native dialog ownership (Qt::Dialog / Qt::Window + transientParent).
// Must ONLY be called outside QEvent::Polish / QEvent::Show (e.g., from
// crab_qt_set_window_owner before show()).
void apply_window_owner(QWidget *child, QWidget *owner) {
    if (!child || child->parentWidget() || is_popup_or_tooltip(child)) {
        return;
    }
    const bool x11 = QGuiApplication::platformName() == QStringLiteral("xcb");
    const Qt::WindowType desired_type = owner ? Qt::Dialog : Qt::Window;
    QWindow *handle = child->windowHandle();
    if ((!owner && (!handle || !handle->transientParent()) && child->windowType() == Qt::Window)
        || (owner && handle && owner->windowHandle()
            && handle->transientParent() == owner->windowHandle()
            && child->windowType() == Qt::Dialog)) {
        return;
    }

    const bool was_visible = child->isVisible();
    if (was_visible) {
        child->hide();
    }
    if (child->windowType() != desired_type) {
        const QPoint pos = child->pos();
        const QSize sz = child->size();
        child->setWindowFlags((child->windowFlags() & ~Qt::WindowType_Mask) | desired_type);
        if (sz.isValid() && !sz.isEmpty()) {
            child->resize(sz);
        }
        if (x11) {
            child->move(pos);
        }
    }
    if (owner) {
        (void)owner->winId();
        (void)child->winId();
    }
    if (QWindow *child_win = child->windowHandle()) {
        child_win->setTransientParent(owner ? owner->windowHandle() : nullptr);
    }
    if (was_visible) {
        child->show();
    }
}

void center_widget_over_owner(QWidget *child, QWidget *owner) {
    if (!child || !owner || is_wayland_platform()) {
        return;
    }
    QScreen *screen = owner->screen();
    if (!screen) {
        screen = QGuiApplication::primaryScreen();
    }
    if (!screen) {
        return;
    }
    const QRect avail = screen->availableGeometry();
    const QRect owner_geom = owner->frameGeometry();
    const QSize child_size = child->size().isValid() && child->width() > 1 && child->height() > 1
        ? child->size()
        : child->sizeHint().expandedTo(QSize(320, 200));

    int x = owner_geom.x() + (owner_geom.width() - child_size.width()) / 2;
    int y = owner_geom.y() + (owner_geom.height() - child_size.height()) / 2;
    const int max_x = qMax(avail.left(), avail.right() + 1 - child_size.width());
    const int max_y = qMax(avail.top(), avail.bottom() + 1 - child_size.height());
    x = qBound(avail.left(), x, max_x);
    y = qBound(avail.top(), y, max_y);
    child->move(x, y);
}

// ---------------------------------------------------------------------------
// Native popup / submenu / tooltip positioning & dismissal helpers
// ---------------------------------------------------------------------------

void configure_popup_or_tooltip_flags(QWidget *w) {
    if (!w) {
        return;
    }
    const Qt::WindowType wt = w->windowType();
    if (wt != Qt::Popup && wt != Qt::ToolTip) {
        return;
    }
    Qt::WindowFlags flags = w->windowFlags();
    Qt::WindowFlags desired = flags | Qt::FramelessWindowHint;
    if (wt == Qt::ToolTip) {
        desired |= Qt::WindowDoesNotAcceptFocus;
#ifndef _WIN32
        // On Windows, Qt::WindowTransparentForInput sets WS_EX_LAYERED without
        // layered alpha attributes, making native Qt::ToolTip widgets invisible.
        // WA_TransparentForMouseEvents already provides click-through on Windows.
        desired |= Qt::WindowTransparentForInput;
#endif
        if (!w->testAttribute(Qt::WA_ShowWithoutActivating)) {
            w->setAttribute(Qt::WA_ShowWithoutActivating, true);
        }
        if (!w->testAttribute(Qt::WA_TransparentForMouseEvents)) {
            w->setAttribute(Qt::WA_TransparentForMouseEvents, true);
        }
    }
    if (flags != desired && !w->isVisible()) {
        w->setWindowFlags(desired);
    }
}

void position_popup_or_tooltip(QWidget *w) {
    if (!w) {
        return;
    }
    const Qt::WindowType wt = w->windowType();
    if (wt != Qt::Popup && wt != Qt::ToolTip) {
        return;
    }
    QWidget *owner = w->parentWidget();
    if (!owner) {
        return;
    }
    // Bind native popup/submenu to its immediate owner's QWindow (critical for
    // Wayland xdg_popup and cascading submenus like Launch As).
    if (QWidget *owner_win_widget = owner->window()) {
        (void)owner_win_widget->winId();
        (void)w->winId();
        if (QWindow *popup_handle = w->windowHandle()) {
            if (QWindow *owner_handle = owner_win_widget->windowHandle()) {
                if (popup_handle->transientParent() != owner_handle) {
                    popup_handle->setTransientParent(owner_handle);
                }
            }
        }
    }

    constexpr int tooltip_gap = 12;
    QPoint anchor = w->pos();
    QPoint placed = anchor;
    bool tooltip_anchored = false;
    if (wt == Qt::ToolTip) {
        if (auto it = g_pointer_pos.find(owner); it != g_pointer_pos.end()) {
            anchor = owner->mapToGlobal(it.value());
            placed = anchor + QPoint(tooltip_gap, tooltip_gap);
            tooltip_anchored = true;
        } else if (!is_wayland_platform()) {
            anchor = QCursor::pos();
            placed = anchor + QPoint(tooltip_gap, tooltip_gap);
            tooltip_anchored = true;
        }
    }

    if (is_wayland_platform()) {
        // On Wayland, Qt converts parent-relative global coordinates from
        // owner->mapToGlobal() into an xdg-positioner with compositor constraint
        // adjustment. Only move tooltips when anchored to a tracked pointer pos.
        if (tooltip_anchored && placed != w->pos()) {
            w->move(placed);
        }
        return;
    }

    QScreen *target = QGuiApplication::screenAt(anchor);
    if (!target) {
        target = owner->screen();
    }
    if (!target) {
        target = QGuiApplication::primaryScreen();
    }
    if (!target) {
        return;
    }
    const QRect bounds = target->availableGeometry();
    const int max_x = qMax(bounds.left(), bounds.right() + 1 - w->width());
    const int max_y = qMax(bounds.top(), bounds.bottom() + 1 - w->height());

    if (tooltip_anchored) {
        if (placed.x() > max_x) {
            placed.setX(anchor.x() - tooltip_gap - w->width());
        }
        if (placed.y() > max_y) {
            placed.setY(anchor.y() - tooltip_gap - w->height());
        }
    } else if (wt == Qt::Popup) {
        // Cascading submenu: flip to the left of the parent popup only when
        // there is insufficient screen space on the right.
        if (owner->windowType() == Qt::Popup && placed.x() > max_x) {
            const int left_x = owner->mapToGlobal(QPoint(0, 0)).x() - w->width();
            if (left_x >= bounds.left()) {
                placed.setX(left_x);
            }
        }
        if (placed.y() > max_y && placed.y() - w->height() >= bounds.top()) {
            placed.ry() -= w->height();
        }
    }
    placed.setX(qBound(bounds.left(), placed.x(), max_x));
    placed.setY(qBound(bounds.top(), placed.y(), max_y));
    if (placed != w->pos()) {
        w->move(placed);
    }
}

void dismiss_popup_chain(QWidget *popup) {
    // Walk from leaf popup up through ancestor popups, sending Escape so Slint's
    // CrabMenuOverlay / CrabDropdown state (`popup.close()` + `dismissed()`) stays
    // 100% synchronized with Qt, then ensure the native widget is hidden.
    QWidget *cur = popup;
    while (cur && cur->windowType() == Qt::Popup) {
        QWidget *next = cur->parentWidget();
        QKeyEvent esc(QEvent::KeyPress, Qt::Key_Escape, Qt::NoModifier);
        QCoreApplication::sendEvent(cur, &esc);
        if (cur->isVisible()) {
            cur->hide();
        }
        cur = next;
    }
}

void close_child_popups_and_tooltips(QWidget *owner, bool tooltips_only) {
    if (!owner) {
        return;
    }
    for (QWidget *child : owner->findChildren<QWidget *>(QString(), Qt::FindDirectChildrenOnly)) {
        if (!child || !child->isVisible()) {
            continue;
        }
        const Qt::WindowType wt = child->windowType();
        if (wt == Qt::ToolTip) {
            child->hide();
        } else if (!tooltips_only && wt == Qt::Popup) {
            dismiss_popup_chain(child);
        }
    }
}

// ---------------------------------------------------------------------------
// Windows DWM dark title bar & high-refresh-rate pacing
// ---------------------------------------------------------------------------

#ifdef _WIN32
int g_dark_title_bars = -1;

void apply_dark_title_bar_to_widget(QWidget *widget) {
    if (!widget || g_dark_title_bars < 0) {
        return;
    }
    if (!widget->isWindow() || is_popup_or_tooltip(widget)) {
        return;
    }
    if (!widget->testAttribute(Qt::WA_WState_Created)) {
        return;
    }
    HWND hwnd = reinterpret_cast<HWND>(widget->winId());
    if (!hwnd) {
        return;
    }
    using DwmSetWindowAttributeFn = HRESULT(WINAPI *)(HWND, DWORD, LPCVOID, DWORD);
    static DwmSetWindowAttributeFn set_attr = []() -> DwmSetWindowAttributeFn {
        if (HMODULE dwm = LoadLibraryExW(L"dwmapi.dll", nullptr, LOAD_LIBRARY_SEARCH_SYSTEM32)) {
            return reinterpret_cast<DwmSetWindowAttributeFn>(
                GetProcAddress(dwm, "DwmSetWindowAttribute")
            );
        }
        return nullptr;
    }();
    if (!set_attr) {
        return;
    }
    const BOOL value = g_dark_title_bars ? TRUE : FALSE;
    // Attribute 20 = DWMWA_USE_IMMERSIVE_DARK_MODE (Windows 10 2004+ / Windows 11);
    // Attribute 19 = pre-2004 Windows 10 fallback.
    if (SUCCEEDED(set_attr(hwnd, 20, &value, sizeof(value)))
        || SUCCEEDED(set_attr(hwnd, 19, &value, sizeof(value)))) {
        RedrawWindow(hwnd, nullptr, nullptr, RDW_INVALIDATE | RDW_FRAME);
    }
}
#endif

// ---------------------------------------------------------------------------
// Unified QApplication event filter (zero polling, strictly event-driven)
// ---------------------------------------------------------------------------

class CrabDesktopBridgeFilter final : public QObject {
public:
    using QObject::QObject;

#ifdef _WIN32
    void kickHighRefreshPacing(QWidget *target) {
        if (!target || !target->isVisible()) {
            return;
        }
        QWidget *top = target->window();
        if (!top || is_popup_or_tooltip(top)) {
            return;
        }
        QScreen *scr = top->screen();
        const qreal hz = scr ? scr->refreshRate() : 60.0;
        if (hz <= 65.0) {
            return;
        }
        const int interval_ms = qBound(1, static_cast<int>(std::floor(1000.0 / hz)), 15);
        m_paced_widget = top;
        m_pace_until.start();
        if (!m_pace_timer.isActive() || m_pace_interval_ms != interval_ms) {
            m_pace_interval_ms = interval_ms;
            m_pace_timer.start(interval_ms, Qt::PreciseTimer, this);
        }
    }

    void timerEvent(QTimerEvent *event) override {
        if (event->timerId() == m_pace_timer.timerId()) {
            if (!m_paced_widget || !m_paced_widget->isVisible() || m_pace_until.elapsed() > 260) {
                m_pace_timer.stop();
                m_paced_widget.clear();
                return;
            }
            m_paced_widget->update();
            return;
        }
        QObject::timerEvent(event);
    }
#endif

    bool eventFilter(QObject *obj, QEvent *event) override {
        const QEvent::Type kind = event->type();

        // 1. Discrete mouse wheel normalization (Linux Wayland/X11 & Windows).
        if (kind == QEvent::Wheel) {
            static thread_local bool forwarding_wheel = false;
            if (!forwarding_wheel) {
                if (auto *widget = qobject_cast<QWidget *>(obj)) {
                    if (QWidget *top = widget->window()) {
                        if (!is_popup_or_tooltip(top)) {
                            close_child_popups_and_tooltips(top, true);
                        }
                    }
#ifdef _WIN32
                    kickHighRefreshPacing(widget);
#endif
                    auto *wheel = static_cast<QWheelEvent *>(event);
                    const QPoint angle_delta = wheel->angleDelta();
                    const bool is_discrete =
                        wheel->phase() == Qt::NoScrollPhase && !angle_delta.isNull();
                    const bool is_angle_only =
                        wheel->pixelDelta().isNull() && !angle_delta.isNull();
                    if (is_discrete || is_angle_only) {
                        const qreal px_per_notch =
                            qMax(1, QApplication::wheelScrollLines()) * 20.0;
                        const QPoint normalized_pixel(
                            qRound(angle_delta.x() * px_per_notch / 120.0),
                            qRound(angle_delta.y() * px_per_notch / 120.0)
                        );
                        if (!normalized_pixel.isNull()) {
                            QWheelEvent rewritten(
                                wheel->position(),
                                wheel->globalPosition(),
                                normalized_pixel,
                                angle_delta,
                                wheel->buttons(),
                                wheel->modifiers(),
                                wheel->phase(),
                                wheel->inverted(),
                                wheel->source(),
                                wheel->pointingDevice()
                            );
                            forwarding_wheel = true;
                            QCoreApplication::sendEvent(obj, &rewritten);
                            forwarding_wheel = false;
                            wheel->setAccepted(rewritten.isAccepted());
                            return true;
                        }
                    }
                }
            }
            return QObject::eventFilter(obj, event);
        }

        auto *widget = qobject_cast<QWidget *>(obj);
        if (!widget) {
            return QObject::eventFilter(obj, event);
        }

#ifdef CRAB_XCB_FRAME
        if (handle_x11_frame(widget, event)) return true;
#endif
        // Track local pointer position on every widget so Wayland/X11/Windows
        // tooltips always anchor to the real cursor without QCursor::pos().
        if (kind == QEvent::MouseMove) {
            auto *mouse = static_cast<QMouseEvent *>(event);
            observe_widget_destruction(widget);
            g_pointer_pos.insert(widget, mouse->pos());
#ifdef _WIN32
            if (mouse->buttons() != Qt::NoButton) {
                kickHighRefreshPacing(widget);
            }
#endif
            return QObject::eventFilter(obj, event);
        }

        // Configure native Qt::Popup / Qt::ToolTip flags during ParentChange (initial
        // creation in `create_child_window_adapter`) and detect `setWindowFlag()` hides
        // from upstream `i-slint-backend-qt`'s `update_window_properties()`.
        // Empirically in Qt 6, `QWidget::setWindowFlag()` on a visible popup with the
        // same parent fires `QEvent::Hide` followed synchronously by `QEvent::WinIdChange`
        // (whereas an intentional Slint `hide()` never fires `WinIdChange`).
        if (kind == QEvent::ParentChange || kind == QEvent::WinIdChange) {
            static thread_local bool configuring_popup_flags = false;
            if (!configuring_popup_flags && is_popup_or_tooltip(widget)) {
                // Show already registered cleanup. WinIdChange also runs after
                // QObject::destroyed, when installing a new observer would leave a stale address.
                const bool hidden_by_flag_change =
                    g_just_hid_popups.remove(widget) || g_visible_popups.remove(widget);
                if (hidden_by_flag_change && !g_pending_popup_reshow.contains(widget)) {
                    g_pending_popup_reshow.insert(widget);
                    QTimer::singleShot(0, widget, [ptr = QPointer<QWidget>(widget)]() {
                        if (!ptr) {
                            return;
                        }
                        if (!g_pending_popup_reshow.remove(ptr)) {
                            return;
                        }
                        if (!ptr->isVisible() && is_popup_or_tooltip(ptr)) {
                            configuring_popup_flags = true;
                            configure_popup_or_tooltip_flags(ptr);
                            configuring_popup_flags = false;
                            position_popup_or_tooltip(ptr);
                            ptr->show();
                        }
                    });
                } else if (kind == QEvent::ParentChange && !widget->isVisible()
                           && !g_pending_popup_reshow.contains(widget)) {
                    configuring_popup_flags = true;
                    configure_popup_or_tooltip_flags(widget);
                    configuring_popup_flags = false;
                }
            }
            if (kind == QEvent::ParentChange) {
                return QObject::eventFilter(obj, event);
            }
        }

        // 2. Native Qt::Popup outside-click dismissal (prevents dropdown reopening bug
        //    while preserving cascading submenus like Launch As).
        if (kind == QEvent::MouseButtonPress && widget->windowType() == Qt::Popup) {
            auto *mouse = static_cast<QMouseEvent *>(event);
            if (!widget->rect().contains(mouse->position().toPoint())) {
                const QPoint global_pos = mouse->globalPosition().toPoint();
                bool inside_ancestor_popup = false;
                QWidget *ancestor = widget->parentWidget();
                while (ancestor) {
                    if (ancestor->windowType() == Qt::Popup) {
                        if (ancestor->rect().contains(ancestor->mapFromGlobal(global_pos))) {
                            inside_ancestor_popup = true;
                            break;
                        }
                    } else {
                        break;
                    }
                    ancestor = ancestor->parentWidget();
                }
                if (!inside_ancestor_popup) {
                    dismiss_popup_chain(widget);
                    event->accept();
                    return true;
                }
            }
        }

        // 3. Suppress synthetic Leave on parent Qt::Popup when a cascading submenu is open.
        if (kind == QEvent::Leave && widget->windowType() == Qt::Popup) {
            const bool inside_or_wayland =
                is_wayland_platform()
                || widget->rect().contains(widget->mapFromGlobal(QCursor::pos()));
            if (inside_or_wayland) {
                for (const QWidget *child :
                     widget->findChildren<QWidget *>(QString(), Qt::FindDirectChildrenOnly)) {
                    if (child && child->isVisible() && child->windowType() == Qt::Popup) {
                        return true;
                    }
                }
            }
        }

        // 4. Pre-show polish: bind popup/tooltip transient parent & position BEFORE
        //    show_sys() maps the surface. NEVER call setWindowFlags() here.
        if (kind == QEvent::Polish) {
            if (is_popup_or_tooltip(widget)) {
                if (widget->windowType() == Qt::ToolTip) {
                    if (QWidget *owner_win = widget->parentWidget()
                            ? widget->parentWidget()->window()
                            : nullptr) {
                        if (g_blocked_windows.contains(owner_win)
                            || !owner_win->isActiveWindow()) {
                            QTimer::singleShot(0, widget, [ptr = QPointer<QWidget>(widget)]() {
                                if (ptr) {
                                    ptr->hide();
                                }
                            });
                            return QObject::eventFilter(obj, event);
                        }
                    }
                }
                position_popup_or_tooltip(widget);
            } else if (!widget->parentWidget()) {
                if (auto owner_it = g_owners.find(widget); owner_it != g_owners.end()) {
                    if (QWidget *owner = owner_it->data()) {
                        rebind_transient_parent_only(widget, owner);
                        if (g_center_on_show.remove(widget)) {
                            center_widget_over_owner(widget, owner);
                        }
                    }
                }
            }
        }

        // 5. Show / WinIdChange: re-verify popup positioning, transient parent,
        //    Windows dark title bars, and deferred owner centering (no setWindowFlags!).
        if (kind == QEvent::Show || kind == QEvent::WinIdChange) {
            if (is_popup_or_tooltip(widget)) {
                if (kind == QEvent::Show) {
                    observe_widget_destruction(widget);
                    g_just_hid_popups.remove(widget);
                    g_pending_popup_reshow.remove(widget);
                    g_visible_popups.insert(widget);
                    position_popup_or_tooltip(widget);
                }
            } else if (!widget->parentWidget()) {
                // The launcher already has Slint's rasterized logo. Share its QIcon
                // with secondary windows instead of converting the SVG per dialog.
                if (kind == QEvent::Show && !m_logo_installed && !g_owners.contains(widget)
                    && widget->testAttribute(Qt::WA_SetWindowIcon) && !widget->windowIcon().isNull()) {
                    m_logo_installed = true;
                    QApplication::setWindowIcon(widget->windowIcon());
                }
                if (auto owner_it = g_owners.find(widget); owner_it != g_owners.end()) {
                    if (QWidget *owner = owner_it->data()) {
                        rebind_transient_parent_only(widget, owner);
                        if (kind == QEvent::Show && g_center_on_show.remove(widget)) {
                            center_widget_over_owner(widget, owner);
                        }
                    }
                }
#ifdef _WIN32
                apply_dark_title_bar_to_widget(widget);
#endif
            }
        }

        // 6. Close owned popups/tooltips when a visible parent window moves or resizes.
        if ((kind == QEvent::Move || kind == QEvent::Resize) && widget->isVisible()) {
            if (is_popup_or_tooltip(widget)) {
                if (kind == QEvent::Resize) {
                    position_popup_or_tooltip(widget);
                }
            } else if (!widget->parentWidget()) {
                close_child_popups_and_tooltips(widget, false);
            }
        }

        // 7. Hide tooltips when a window is blocked by a modal dialog or deactivated.
        if (kind == QEvent::WindowBlocked && !widget->parentWidget()) {
            observe_widget_destruction(widget);
            g_blocked_windows.insert(widget);
            close_child_popups_and_tooltips(widget, true);
        } else if (kind == QEvent::WindowUnblocked && !widget->parentWidget()) {
            g_blocked_windows.remove(widget);
        } else if (kind == QEvent::ActivationChange && !widget->parentWidget()
                   && !widget->isActiveWindow()) {
            close_child_popups_and_tooltips(widget, true);
        }

        // 8. Track popup/tooltip hides (to distinguish `setWindowFlag` hides from
        //    intentional Slint `hide()`), and flush Qt DeferredDelete promptly when
        //    secondary windows hide.
        if (kind == QEvent::Close || kind == QEvent::DeferredDelete) {
            g_visible_popups.remove(widget);
            g_just_hid_popups.remove(widget);
            g_pending_popup_reshow.remove(widget);
        }
        if (kind == QEvent::Hide) {
            if (is_popup_or_tooltip(widget)) {
                if (g_visible_popups.remove(widget)) {
                    g_just_hid_popups.insert(widget);
                    QTimer::singleShot(0, qApp, [ptr = QPointer<QWidget>(widget)]() {
                        if (ptr) {
                            g_just_hid_popups.remove(ptr);
                        }
                    });
                }
            } else if (!widget->parentWidget()) {
                QTimer::singleShot(0, qApp, []() {
                    QCoreApplication::sendPostedEvents(nullptr, QEvent::DeferredDelete);
                });
            }
        }

        return QObject::eventFilter(obj, event);
    }

private:
    bool m_logo_installed = false;
#ifdef _WIN32
    QBasicTimer m_pace_timer;
    QElapsedTimer m_pace_until;
    QPointer<QWidget> m_paced_widget;
    int m_pace_interval_ms = 8;
#endif
};

void ensure_app_filters_installed() {
    if (!qApp || g_app_filters_installed) {
        return;
    }
    qApp->installEventFilter(new CrabDesktopBridgeFilter(qApp));
    g_app_filters_installed = true;
}

} // namespace

extern "C" {

const char *crab_qt_runtime_version(void) {
    return qVersion();
}

void crab_qt_install_app_filters(void) {
    ensure_app_filters_installed();
}

bool crab_qt_is_window_bound(uint64_t window_id) {
    if (!qApp || window_id == 0) {
        return false;
    }
    auto it = g_windows.find(window_id);
    if (it == g_windows.end()) {
        return false;
    }
    if (it->isNull()) {
        g_windows.erase(it);
        return false;
    }
    return true;
}

bool crab_qt_bind_window_by_pos(
    uint64_t window_id,
    int probe_x,
    int probe_y,
    int restore_x,
    int restore_y
) {
    ensure_app_filters_installed();
    if (!qApp || window_id == 0) {
        return false;
    }
    const QPoint target(probe_x, probe_y);
    for (QWidget *w : QApplication::topLevelWidgets()) {
        if (!w || w->parentWidget() || is_popup_or_tooltip(w)) {
            continue;
        }
        if (w->pos() == target) {
            w->move(restore_x, restore_y);
            if (!w->isVisible() && restore_x == 0 && restore_y == 0) {
                w->setAttribute(Qt::WA_Moved, false);
            }
            track_widget(window_id, w);
            return true;
        }
    }
    return false;
}

bool crab_qt_register_window(uint64_t window_id, bool expect_visible) {
    ensure_app_filters_installed();
    return resolve_window(window_id, expect_visible) != nullptr;
}

bool crab_qt_set_window_owner(uint64_t window_id, uint64_t owner_id, bool owner_visible) {
    ensure_app_filters_installed();
    QWidget *child = resolve_window(window_id, false);
    if (!child || child->parentWidget() || is_popup_or_tooltip(child)) {
        return false;
    }
    if (owner_id == 0) {
        g_owners.remove(child);
        g_center_on_show.remove(child);
        apply_window_owner(child, nullptr);
        return true;
    }
    QWidget *owner = resolve_window(owner_id, owner_visible);
    if (!owner || owner == child || owner->parentWidget() || is_popup_or_tooltip(owner)) {
        return false;
    }
    // Reject ownership cycles.
    const QWidget *cursor = owner;
    while (cursor) {
        if (cursor == child) {
            return false;
        }
        auto it = g_owners.find(cursor);
        cursor = (it != g_owners.end()) ? it->data() : nullptr;
    }
    g_owners.insert(child, QPointer<QWidget>(owner));
    apply_window_owner(child, owner);
    return true;
}

bool crab_qt_set_window_modality(uint64_t window_id, int modality) {
    ensure_app_filters_installed();
    QWidget *widget = resolve_window(window_id, false);
    if (!widget || widget->parentWidget() || is_popup_or_tooltip(widget)) {
        return false;
    }
    const Qt::WindowModality target = modality == 1
        ? Qt::WindowModal
        : (modality == 2 ? Qt::ApplicationModal : Qt::NonModal);
    if (widget->windowModality() == target) {
        return true;
    }
    // Modality is normally set before show(); only remap if already visible.
    const bool was_visible = widget->isVisible();
    if (was_visible) {
        widget->hide();
    }
    widget->setWindowModality(target);
    if (was_visible) {
        widget->show();
    }
    return true;
}

bool crab_qt_center_on_owner_before_show(uint64_t window_id) {
    ensure_app_filters_installed();
    QWidget *child = resolve_window(window_id, false);
    if (!child) {
        return false;
    }
    auto it = g_owners.find(child);
    if (it == g_owners.end() || it->isNull()) {
        return false;
    }
    g_center_on_show.insert(child);
    if (!is_wayland_platform()) {
        center_widget_over_owner(child, it->data());
    }
    return true;
}

uint8_t *crab_qt_snapshot_transparent(uint64_t window_id, int *out_width, int *out_height) {
    ensure_app_filters_installed();
    QWidget *widget = resolve_window(window_id, false);
    if (!widget) {
        return nullptr;
    }
    const QSize sz = widget->size();
    if (!sz.isValid() || sz.width() <= 0 || sz.height() <= 0) {
        return nullptr;
    }
    QImage image(sz, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::transparent);
    widget->render(&image, QPoint(), QRegion(), QWidget::DrawChildren);
    return pack_rgba8_image(image, out_width, out_height);
}

uint8_t *crab_qt_standard_dialog_icon(int kind, int size_px, int *out_width, int *out_height) {
    if (!qApp || !qApp->style()) {
        return nullptr;
    }
    const int clamped = qBound(16, size_px, 256);
    QStyle::StandardPixmap sp = QStyle::SP_MessageBoxInformation;
    switch (kind) {
        case 0: sp = QStyle::SP_MessageBoxWarning; break;
        case 1: sp = QStyle::SP_MessageBoxInformation; break;
        case 2: sp = QStyle::SP_MessageBoxCritical; break;
        case 3: sp = QStyle::SP_MessageBoxQuestion; break;
        default: break;
    }
    const QIcon icon = qApp->style()->standardIcon(sp);
    if (icon.isNull()) {
        return nullptr;
    }
    const QPixmap pm = icon.pixmap(QSize(clamped, clamped));
    if (pm.isNull()) {
        return nullptr;
    }
    return pack_rgba8_image(pm.toImage(), out_width, out_height);
}

uint8_t *crab_qt_read_scaled_jpeg(
    const uint8_t *data,
    size_t len,
    int max_edge,
    int *out_width,
    int *out_height
) {
    if (!data || len == 0 || max_edge <= 0) {
        return nullptr;
    }
    QByteArray raw = QByteArray::fromRawData(
        reinterpret_cast<const char *>(data),
        static_cast<qsizetype>(len)
    );
    QBuffer buffer(&raw);
    if (!buffer.open(QIODevice::ReadOnly)) {
        return nullptr;
    }
    QImageReader reader(&buffer, "jpeg");
    reader.setAutoTransform(true);
    const QSize orig = reader.size();
    if (!orig.isValid() || orig.width() > 4096 || orig.height() > 4096
        || static_cast<qint64>(orig.width()) * orig.height() > 8LL * 1024 * 1024
        || !reader.supportsOption(QImageIOHandler::ScaledSize)) {
        return nullptr;
    }
    if (orig.width() > max_edge || orig.height() > max_edge) {
        reader.setScaledSize(orig.scaled(max_edge, max_edge, Qt::KeepAspectRatio));
    }
    const QImage img = reader.read();
    if (img.isNull()) {
        return nullptr;
    }
    return pack_rgba8_image(img, out_width, out_height);
}

void crab_qt_free_buffer(uint8_t *ptr) {
    std::free(ptr);
}

void crab_qt_set_dark_title_bars(bool dark) {
#ifdef _WIN32
    g_dark_title_bars = dark ? 1 : 0;
    ensure_app_filters_installed();
    if (!qApp) {
        return;
    }
    for (QWidget *widget : QApplication::topLevelWidgets()) {
        apply_dark_title_bar_to_widget(widget);
    }
#else
    Q_UNUSED(dark);
#endif
}

} // extern "C"
