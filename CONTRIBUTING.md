# Contributing to CrabMC

Thank you for your interest in contributing to **CrabMC**!

## Getting Started

### Prerequisites

- **Rust** (stable toolchain via [rustup](https://rustup.rs/))
- **Linux** system libraries for Slint (Wayland/X11, OpenGL/EGL, Fontconfig, D-Bus)
- **Git**

### Building Locally

```bash
git clone https://github.com/CrabMCC/CrabMC.git
cd CrabMC
cargo check
cargo run
```

For release builds:

```bash
cargo build --release
```

### Faster Development Builds

Use the release-based development profile for optimized builds with incremental
compilation:

```bash
cargo run --profile fast-release
```

On native Linux GNU builds, opt in to Clang and Mold for a single Cargo command.
For example, on x86-64:

```bash
CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER="$PWD/tools/clang-mold" \
  cargo run --profile fast-release
```

The same override works with `cargo run` and `cargo run --release`. The wrapper
uses `cc` if Clang or `ld.mold` is unavailable. Keep using plain Cargo commands
for cross-compilation or builds that need a custom linker or SDK. Official
builds use the `release` profile.

### Experimental Rendering Backends

By default, CrabMC uses **`winit-software`** on both Linux and Windows (lowest RAM usage, zero GPU/VRAM overhead, fast startup, and full compatibility with `vendor/slint-winit`).

Alternative backends are available for experimental testing via `--backend <name>` or `SLINT_BACKEND=<name>`:

- **Winit + Software (official default):**
  ```bash
  ./target/release/crabmc
  # or explicitly:
  ./target/release/crabmc --backend winit-software
  ```
- **Winit + FemtoVG (experimental OpenGL renderer):**
  ```bash
  ./target/release/crabmc --backend winit-femtovg
  # or:
  SLINT_BACKEND=winit-femtovg ./target/release/crabmc
  ```
- **Qt 6 (`backend-qt`, optional & experimental):**
  Disabled by default so standard and release builds have no Qt dependency. Requires Qt 6 development headers (`qt6-qtbase-devel` / `qmake6` on Fedora) and a C++ compiler at build time:
  ```bash
  cargo build --release --features backend-qt
  ./target/release/crabmc --backend qt
  # Force Wayland or X11 (XCB) on Linux:
  QT_QPA_PLATFORM=wayland ./target/release/crabmc --backend qt
  QT_QPA_PLATFORM=xcb ./target/release/crabmc --backend qt
  ```

**Current `backend-qt` experimental limitations:**
- Higher memory and startup cost than `winit-software` (+46–55 MiB RSS and ~2× startup time due to `QApplication`/`Qt6Widgets`, still CPU-rendered via `QPainter` with 0 VRAM).
- Native Window Ownership for secondary `Window`s and native OS modal dialogs are not exposed by Slint's current public API (`i-slint-backend-qt` only parents `PopupWindow` / `ToolTip` / `Menu` via `Qt::Popup`).
- Winit-specific window hooks (resize persistence, Winit min-size/Escape handlers, and Windows DWM undecorated shadow/corners) are inactive under Qt.
- `CrabContextMenu` is currently an in-window overlay (`Rectangle`) rather than a `PopupWindow`, while `CrabDropdown` and tooltips use `PopupWindow` (`Qt::Popup`).

## Development Guidelines

- Follow the architectural and UI guidelines described in `AGENTS.md`.
- Keep changes focused, minimal, and consistent with existing Rust and Slint code style.
- Format code before submitting:
  ```bash
  cargo fmt --all
  ```
- Ensure the project compiles cleanly without warnings:
  ```bash
  cargo check
  ```
- Never commit API keys, tokens, credentials, personal data, or build artifacts.

### Slint UI structure

`ui/app.slint` is the Slint build entry point. It assembles the main window and re-exports the interfaces used by Rust. Shared theme tokens and localized strings live in `ui/theme.slint` and `ui/strings.slint`.

- `ui/views/` contains windows by domain: `accounts`, `instances`, `mods`, `java`, `launch`, `updates`, `settings`, `dialogs`, and `launcher`.
- `ui/components/` contains reusable pieces: `controls`, `navigation`, `feedback`, `layout`, `accounts`, `instances`, `settings`, and `icons`. The instance sidebar is in `components/navigation/` alongside the toolbar and context menus.

## Commit Messages

Commit messages should be written in English, concise, and start with a single relevant emoji:

- `🐛 Fix Forge library resolution`
- `⚡ Improve startup performance`
- `🎨 Refine instance grid spacing`
- `✨ Add Quilt modloader support`
- `📝 Update README`

Avoid prefixes like `feat:`, `fix:`, or `chore:`.

## Pull Requests

1. Fork the repository and create a branch from `main`.
2. Make your changes and verify them locally.
3. Open a Pull Request clearly describing what changed and why.
