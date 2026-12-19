// Included by desktop.cpp on Linux only. Wayland decorations belong to Qt's
// shell integration. The client title strip below is used only with xcb.
#include <QtGui/QPainter>
#include <QtGui/QPainterPath>
#include <QtGui/QGuiApplication>
#include <QtGui/QWindow>
#include <QtWidgets/QToolButton>
#include <QtWidgets/QStyleOptionToolButton>
#if QT_CONFIG(xcb) && __has_include(<xcb/xcb.h>)
#include <xcb/xcb.h>
#define CRAB_XCB_FRAME
#endif

namespace {
bool x11_frame = false;

#ifdef CRAB_XCB_FRAME
// Ask the WM for its own menu. X11 root coordinates are native pixels,
// including on mixed-DPI desktops. There is no application menu fallback.
void request_system_menu(QWidget *window, const QMouseEvent *mouse) {
    auto *x11 = qApp->nativeInterface<QNativeInterface::QX11Application>();
    if (!x11) return;
    auto *connection = x11->connection();
    constexpr char name[] = "_GTK_SHOW_WINDOW_MENU";
    const auto id = static_cast<xcb_window_t>(window->winId());
    auto atom_cookie = xcb_intern_atom(connection, true, sizeof(name) - 1, name);
    auto pointer_cookie = xcb_query_pointer(connection, id);
    auto *atom = xcb_intern_atom_reply(connection, atom_cookie, nullptr);
    auto *position = xcb_query_pointer_reply(connection, pointer_cookie, nullptr);
    if (atom && atom->atom && position && position->same_screen) {
        xcb_client_message_event_t message{};
        message.response_type = XCB_CLIENT_MESSAGE;
        message.format = 32;
        message.window = id;
        message.type = atom->atom;
        message.data.data32[0] = mouse->pointingDevice()->systemId();
        message.data.data32[1] = position->root_x;
        message.data.data32[2] = position->root_y;
        xcb_send_event(connection, false, position->root,
                       XCB_EVENT_MASK_SUBSTRUCTURE_REDIRECT | XCB_EVENT_MASK_SUBSTRUCTURE_NOTIFY,
                       reinterpret_cast<const char *>(&message));
        xcb_flush(connection);
    }
    free(position);
    free(atom);
}

// Some styles return fixed dark title-bar pixmaps even on a dark palette.
// Use the theme foreground and keep the style's hover and press feedback.
class FrameButton final : public QToolButton {
    QStyle::StandardPixmap symbol;
public:
    FrameButton(QWidget *parent, QStyle::StandardPixmap symbol, const QString &label)
        : QToolButton(parent), symbol(symbol) {
        setAutoRaise(true);
        setFocusPolicy(Qt::NoFocus);
        setAccessibleName(label);
    }
protected:
    void paintEvent(QPaintEvent *) override {
        QPainter painter(this);
        QStyleOptionToolButton option;
        initStyleOption(&option);
        style()->drawComplexControl(QStyle::CC_ToolButton, &option, &painter, this);
        QColor ink = palette().windowText().color();
        if (!isEnabled()) ink.setAlpha(100);
        painter.setPen(QPen(ink, 1.5));
        painter.setRenderHint(QPainter::Antialiasing);
        if (symbol == QStyle::SP_TitleBarMinButton) {
            painter.drawLine(7, 16, 17, 16);
        } else if (symbol == QStyle::SP_TitleBarCloseButton) {
            painter.drawLine(8, 8, 16, 16);
            painter.drawLine(16, 8, 8, 16);
        } else if (window()->isMaximized()) {
            painter.drawRect(7, 10, 7, 7);
            painter.drawPolyline(QPolygon({{10, 9}, {10, 7}, {17, 7}, {17, 14}, {15, 14}}));
        } else {
            painter.drawRect(7, 8, 10, 8);
        }
    }
};

class LauncherTitle final : public QWidget {
    QToolButton *minimize;
    QToolButton *maximize;
    QToolButton *closeButton;
    bool canMaximize() const {
        return window()->minimumSize() != window()->maximumSize();
    }
    void toggleMaximized() {
        if (window()->isMaximized()) window()->showNormal();
        else if (canMaximize()) window()->showMaximized();
    }
    void syncGeometry() {
        auto *w = window();
        setVisible(!w->isFullScreen());
        setGeometry(0, 0, w->width(), 30);
        closeButton->setGeometry(width()-27, 4, 24, 24);
        maximize->setGeometry(width()-51, 4, 24, 24);
        minimize->setGeometry(width()-75, 4, 24, 24);
        maximize->setEnabled(canMaximize() || w->isMaximized());
        maximize->setAccessibleName(w->isMaximized() ? tr("Restore") : tr("Maximize"));
        maximize->update();
        if (w->isMaximized() || w->isFullScreen()) {
            w->clearMask();
        } else {
            QPainterPath outline;
            outline.addRoundedRect(QRectF(w->rect()), 6, 6);
            w->setMask(QRegion(outline.toFillPolygon().toPolygon()));
        }
    }
public:
    explicit LauncherTitle(QWidget *parent) : QWidget(parent) {
        setObjectName(QStringLiteral("crab-launcher-title"));
        minimize = new FrameButton(this, QStyle::SP_TitleBarMinButton, tr("Minimize"));
        maximize = new FrameButton(this, QStyle::SP_TitleBarMaxButton, tr("Maximize"));
        closeButton = new FrameButton(this, QStyle::SP_TitleBarCloseButton, tr("Close"));
        connect(minimize, &QToolButton::clicked, parent, &QWidget::showMinimized);
        connect(maximize, &QToolButton::clicked, this, &LauncherTitle::toggleMaximized);
        connect(closeButton, &QToolButton::clicked, parent, &QWidget::close);
        connect(parent, &QWidget::windowTitleChanged, this, [this]{ update(); });
        connect(parent, &QWidget::windowIconChanged, this, [this]{ update(); });
        parent->installEventFilter(this);
        syncGeometry();
    }
protected:
    void paintEvent(QPaintEvent *) override {
        QPainter p(this);
        p.fillRect(rect(), palette().window());
        window()->windowIcon().paint(&p, QRect(9, 5, 20, 20));
        const auto label = rect().adjusted(78, 0, -78, 0);
        p.setPen(palette().windowText().color());
        p.drawText(label, Qt::AlignCenter | Qt::TextSingleLine,
                   fontMetrics().elidedText(window()->windowTitle(), Qt::ElideRight, label.width()));
    }
    bool eventFilter(QObject *obj, QEvent *event) override {
        if (obj != parentWidget()) return false;
        if (event->type() == QEvent::WindowStateChange || event->type() == QEvent::Resize)
            syncGeometry();
        return false;
    }
    void mousePressEvent(QMouseEvent *e) override {
        if (e->button() == Qt::RightButton) request_system_menu(window(), e);
        else if (e->button() == Qt::LeftButton && window()->windowHandle())
            window()->windowHandle()->startSystemMove();
    }
    void mouseDoubleClickEvent(QMouseEvent *e) override {
        if (e->button() == Qt::LeftButton) toggleMaximized();
    }
};

bool handle_x11_frame(QWidget *widget, QEvent *event) {
    const auto kind = event->type();
    if (!x11_frame || (kind != QEvent::Show && kind != QEvent::MouseButtonPress))
        return false;
    QWidget *w = widget->window();
    if (!(w->windowFlags() & Qt::FramelessWindowHint)
        || (w->windowType() != Qt::Window && w->windowType() != Qt::Dialog)) return false;
    if (kind == QEvent::Show && widget == w && !w->windowTitle().isEmpty()
        && !w->property("crabFrame").toBool()) {
        w->setProperty("crabFrame", true);
        new LauncherTitle(w);
    }
    if (kind != QEvent::MouseButtonPress
        || !w->property("crabFrame").toBool() || !w->windowHandle()) return false;
    auto *mouse = static_cast<QMouseEvent *>(event);
    auto pos = widget->mapTo(w, mouse->position().toPoint());
    Qt::Edges edges;
    if (!w->isMaximized() && !w->isFullScreen()) {
        if (w->minimumWidth() < w->maximumWidth()) {
            if (pos.x() < 4) edges |= Qt::LeftEdge;
            if (pos.x() >= w->width()-4) edges |= Qt::RightEdge;
        }
        if (w->minimumHeight() < w->maximumHeight()) {
            if (pos.y() < 4) edges |= Qt::TopEdge;
            if (pos.y() >= w->height()-4) edges |= Qt::BottomEdge;
        }
    }
    if (!edges) return false;
    if (kind == QEvent::MouseButtonPress && mouse->button() == Qt::LeftButton)
        return w->windowHandle()->startSystemResize(edges);
    return false;
}
#endif
} // namespace

extern "C" bool crab_qt_uses_x11_frame() { return x11_frame; }

extern "C" void crab_qt_apply_decorations(uint32_t bg, uint32_t fg) {
    if (!qApp) return;
    crab_qt_install_app_filters();
#ifdef CRAB_XCB_FRAME
    x11_frame = QGuiApplication::platformName() == QStringLiteral("xcb");
#endif
    QPalette colors = QApplication::palette();
    for (auto role : {QPalette::Window, QPalette::Button, QPalette::Base})
        colors.setColor(role, QColor::fromRgb(bg));
    for (auto role : {QPalette::WindowText, QPalette::ButtonText, QPalette::Text})
        colors.setColor(role, QColor::fromRgb(fg));
    QApplication::setPalette(colors);
}
