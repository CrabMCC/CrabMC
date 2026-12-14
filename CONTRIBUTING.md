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

The default build enables Slint's Qt backend from `vendor/slint-qt`. On Fedora,
install the Qt 6 development headers and C++ compiler with:

```bash
sudo dnf install qt6-qtbase-devel gcc-c++
cargo run --release
```

Use `QMAKE=/usr/bin/qmake6` to select Qt 6 explicitly when multiple Qt
installations are present. Qt-linked binaries require the matching Qt runtime
libraries and platform plugin. Fedora provides Wayland support in `qt6-qtwayland`.

Backend selection prioritizes `--backend`, then `SLINT_BACKEND`, then Qt.
When Qt was unavailable at build time, the launcher defaults to Winit Software.
You can also build explicitly without Qt or switch at launch:

```bash
cargo run --release --no-default-features
cargo run --release -- --backend winit-software
SLINT_BACKEND=winit-femtovg cargo run --release
QT_QPA_PLATFORM=xcb cargo run --release -- --backend qt
```

Winit-specific native hooks, such as Windows DWM styling and drag-and-drop
handlers, are available when running with Winit.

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

Commit messages must be written in English, concise, and follow [Conventional Commits](https://www.conventionalcommits.org/) (`type(scope): description` or `type: description`). Do not use emojis or Gitmoji prefixes:

- `fix(forge): correct library resolution`
- `perf(startup): reduce initial metadata allocations`
- `style(ui): refine instance grid spacing`
- `feat(modloaders): add quilt support`
- `docs(readme): update installation instructions`
- `chore(release): finalize windows packaging and project documentation`

## Pull Requests

1. Fork the repository and create a branch from `main`.
2. Make your changes and verify them locally.
3. Open a Pull Request clearly describing what changed and why.
