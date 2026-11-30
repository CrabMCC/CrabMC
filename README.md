<div align="center">

<img src="assets/branding/logo-full.svg" alt="Crab Launcher" width="280" />

<img src="assets/branding/logo-icon.svg" alt="Crab Launcher icon" width="64" />

<h3>A fast, minimalist, native Minecraft launcher built with Rust and Slint.</h3>

<p>
  <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/Rust-2021-orange?style=flat&logo=rust&logoColor=white" alt="Rust" /></a>
  <a href="https://slint.dev/"><img src="https://img.shields.io/badge/Slint-1.19-2379F4?style=flat&logoColor=white" alt="Slint" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-GPL--3.0-blue?style=flat" alt="License: GPL-3.0" /></a>
  <img src="https://img.shields.io/badge/Platform-Windows%20%7C%20Linux-lightgrey?style=flat" alt="Platform: Windows | Linux" />
  <a href="https://github.com/vegecederi/crablauncher/releases"><img src="https://img.shields.io/github/v/release/vegecederi/crablauncher?include_prereleases&style=flat&label=Release" alt="Latest Release" /></a>
  <a href="https://github.com/vegecederi/crablauncher/stargazers"><img src="https://img.shields.io/github/stars/vegecederi/crablauncher?style=flat&label=Stars" alt="GitHub Stars" /></a>
</p>

</div>

---

Crab Launcher is an independent, minimalist launcher for Minecraft: Java Edition built from the ground up with Rust and Slint, focusing on speed, reliability, customization, and a clean native user interface.

## Features

- **Native & Lightweight**: Built from scratch in Rust and Slint with no Electron, WebView, or browser runtime overhead.
- **Guided First-Run Setup**: Streamlined onboarding for language, appearance (themes, icon packs, fonts), Java detection/download, and account setup.
- **Instance Management**: Isolated `.minecraft/` directories per instance, custom groups, drag-and-drop organization, instance copying, and customizable layouts.
- **Multiple Modloaders**: Built-in support for **Fabric**, **Forge**, **NeoForge**, **Quilt**, and **LiteLoader**.
- **Integrated Content Downloader**: Browse, filter, and install mods, resource packs, and shader packs directly from Modrinth, with dependency verification and update checks.
- **Automatic Java Management**: Auto-detects local Java runtimes and downloads managed runtimes from Mojang, Adoptium, Azul, or IBM Semeru.
- **Themes, Icon Packs & Fonts**: Full theme engine with official light, dark, and special themes, custom theme import, bundled icon packs, and customizable interface/console typography.
- **Localization**: Available in **English** and **Brazilian Portuguese (`pt-BR`)**.
- **Account Management**: Microsoft authentication (Device Code Flow with QR Code) backed by the operating system's credential vault, plus offline accounts.
- **Advanced Instance Customization**: Per-instance memory, custom arguments, worlds/servers/screenshots/logs management, and Linux performance tweaks (GameMode, MangoHud, Zink, GPU selection).
- **Modpack Instances**: Browse and install Modrinth modpacks, or import local Modrinth (`.mrpack` / `.zip`) or Prism/MultiMC instance archives (`.zip`).
- **Legacy Minecraft Support**: Compatible with Alpha, Beta, legacy, and modern Minecraft versions.
- **Click & Apply Settings**: Immediate persistence, custom folder paths, console history controls, and configurable download concurrency, retries, and HTTP timeouts.

## Supported Platforms

- **Windows (x86_64)** — Installer (`.exe`) and Portable (`.zip`)
- **Linux (x86_64)** — AppImage (`.AppImage`) and Archive (`.tar.gz`), XDG Base Directory compliant, Wayland & X11

## Download & Installation

Pre-built binaries are published on the [GitHub Releases](https://github.com/vegecederi/crablauncher/releases) page. End users do **not** need Rust, Cargo, or Git installed.

### Windows (x86_64)

- **Installer (`Crab-<version>-windows-x64-setup.exe`)** — Recommended for most users:
  1. Download and run `Crab-<version>-windows-x64-setup.exe`.
  2. Follow the setup wizard to choose the installation folder and optional Desktop / Start Menu shortcuts.
  3. Launch Crab Launcher when installation finishes.
  - **SmartScreen notice**: Early alpha builds are not digitally code-signed yet. Verify the file checksum against `SHA256SUMS.txt` before selecting **More info → Run anyway** if Windows SmartScreen prompts.
  - **Manual updates**: Run a newer installer over your existing installation. All instances, worlds, accounts, and settings stored under `%APPDATA%\crab\crab` are preserved.

- **Portable (`Crab-<version>-windows-x64-portable.zip`)** — No installation required:
  1. Extract the `.zip` archive to any writable folder.
  2. Run `crab-launcher.exe`.
  - Because `portable.txt` is bundled next to the executable, all data (instances, settings, themes, caches) is stored inside the local `data\` folder.
  - **Manual updates**: Extract the new release into the same folder, replacing `crab-launcher.exe` and docs without deleting `data\` or `portable.txt`.

### Linux (x86_64)

- **AppImage (`Crab-<version>-linux-x64.AppImage`)** — Universal single-file package:
  ```bash
  chmod +x Crab-<version>-linux-x64.AppImage
  ./Crab-<version>-linux-x64.AppImage
  ```
  *(If your distribution does not include FUSE2, run with `--appimage-extract-and-run` or install `fuse`/`libfuse2`.)*

- **Archive (`Crab-<version>-linux-x64.tar.gz`)**:
  ```bash
  tar -xzf Crab-<version>-linux-x64.tar.gz
  cd Crab-<version>-linux-x64
  ./crab-launcher
  ```
  To register the application menu entry and icons under `~/.local/share` (no root required), run `./install-desktop.sh`.
  - User data is stored following the XDG specification (`~/.config/crab`, `~/.local/share/crab`, `~/.cache/crab`) and is preserved across manual updates.
  - Optional portable mode: create an empty `portable.txt` file next to `crab-launcher` to store all data in `./data/`.

### Verify Checksums

Every release includes `SHA256SUMS.txt`. You can verify your download before running it:

```bash
# Linux
sha256sum -c --ignore-missing SHA256SUMS.txt
```

```powershell
# Windows (PowerShell)
Get-FileHash .\Crab-<version>-windows-x64-setup.exe -Algorithm SHA256
```

> **Note:** Crab Launcher v0.1.0 does not include an automatic updater. Future releases can be installed manually over existing installations without losing your data.

## Building from Source

### Dependencies

- **Rust** (stable toolchain)
- **Linux**: `pkg-config`, `fontconfig`, `dbus`, `libxkbcommon`, Wayland/X11 client libraries, OpenGL/EGL development headers
- **Windows**: Visual Studio Build Tools (MSVC)

### Build & Run

```bash
git clone https://github.com/vegecederi/crablauncher.git
cd crablauncher
cargo run --release
```

### Optional Environment Variables

Set `CRAB_CURSEFORGE_API_KEY` in the launcher's environment to enable the optional CurseForge integration. Microsoft sign-in uses the project's built-in public client ID and does not require an environment variable or client secret.

## Contributing

Contributions are welcome! Please read [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request.

## License

Crab Launcher is licensed under the **GNU General Public License v3.0** — see [LICENSE](LICENSE) for the full text.

Third-party libraries, icons, fonts, and brand assets are documented in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## Terms and Privacy

See the [Terms of Use](TERMS.md) and [Privacy Policy](PRIVACY.md).

## Disclaimer

Crab Launcher is an independent open-source project and is **not** affiliated with, endorsed by, or associated with **Mojang Studios** or **Microsoft Corporation**. Minecraft is a trademark of Mojang Synergies AB.
