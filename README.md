<div align="center">
  <a>
    <picture>
      <source media="(prefers-color-scheme: light)" srcset="app/resources/branding/logos/logo-full-dark.svg" />
      <source media="(prefers-color-scheme: dark)" srcset="app/resources/branding/logos/logo-full.svg" />
      <img src="app/resources/branding/logos/logo-full.svg" alt="CrabMC" width="320" />
    </picture>
  </a>
</div>

<br />

**CrabMC** is a custom launcher for Minecraft: Java Edition built with Rust and Slint (Qt Backend) that focuses on speed, reliability, and simplicity.

It provides isolated instance management, built-in modloader installers (Fabric, Forge, NeoForge, Quilt, LiteLoader), integrated Modrinth, CurseForge, FTB, and Technic support, managed Java runtimes, custom themes, and native Windows & Linux performance.

## Installation

- All downloads and instructions for CrabMC can be found [here](https://github.com/CrabMCC/CrabMC/releases)
- Last build status: https://github.com/CrabMCC/CrabMC/actions

Pre-built packages are available for:

- **Windows (x86_64)** — Installer (`.exe`) and Portable (`.zip`)
- **Linux (x86_64)** — AppImage (`.AppImage`) and Archive (`.tar.gz`)

CrabMC uses Calendar Versioning (`YY.MM` for regular releases, `YY.MM.PATCH` for corrective releases within the same month, e.g. `26.12`, `26.12.1`, `27.01`).

## Building from Source

Requires the stable **Rust** toolchain (and Slint system libraries on Linux: `pkg-config`, `fontconfig`, `dbus`, `libxkbcommon`, Wayland/X11, OpenGL/EGL).

```bash
git clone https://github.com/CrabMCC/CrabMC.git
cd CrabMC
cargo run --release
```

## Help & Support

- Bug reports and feature requests: [GitHub Issues](https://github.com/CrabMCC/CrabMC/issues)
- Contributing guidelines: [CONTRIBUTING.md](CONTRIBUTING.md)

## License & Legal

CrabMC is licensed under the [GNU General Public License v3.0](LICENSE). See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md), [Terms of Use](TERMS.md), and [Privacy Policy](PRIVACY.md).

CrabMC is an independent open-source project and is not affiliated with, endorsed by, or associated with Mojang Studios or Microsoft Corporation.
