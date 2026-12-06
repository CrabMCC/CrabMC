# Changelog

All notable changes to Crab Launcher are documented in this file.

## [0.1.10] - 2026-12-06

### Rebrand & UI Refinements
- **Official Rebrand to CrabMC**: Renamed the project, UI titles, dialogs, executable (`crabmc` / `crabmc.exe`), installers, Linux/Windows icons (regenerated from the new logo), packaging, translations, and CI workflows from Crab Launcher to **CrabMC** while preserving existing user data, instances, accounts, and Microsoft auth identifiers.
- **Add Instance Layout & Modloader Refresh**: Added a `Refresh` button for modloaders, repositioned both `Refresh` buttons below their respective side containers, and removed the `<Version> • <Modloader>` footer label.
- **Radio Button Centering**: Fixed sub-pixel misalignment of the inner dot in `CrabRadioButton` across all themes and DPI scale factors.
- **Global Settings — Java Sub-Tabs**: Split the Java category into **General** and **Installations** sub-tabs using the launcher's standard sub-tab bar.
- **Unified Split Button Hover**: Introduced shared `CrabSplitButton` so hovering either the main button or chevron applies a simultaneous hover state and a single continuous outline around the whole control.

### Fixes & Improvements
- **CurseForge API Key in Release Builds**: Fixed `.github/workflows/release.yml` so `secrets.CURSEFORGE_API_KEY` is injected during Linux and Windows release builds (with `cargo:rerun-if-env-changed=CURSEFORGE_API_KEY` in `build.rs`), without exposing the key in source, logs, or commits.
- **Redesigned Warnings, Error Banners & Empty States**: Upgraded shared `CrabPanelState`, `CrabErrorBanner`, and `CrabStatusBanner` with semantic icons, theme colors, automatic word wrap, and centered Empty States across Add Instance, Content Downloaders, and Edit Instance, showing accurate error details instead of generic connection messages.
- **Run Setup Again Fixed**: Wired `Settings → General → Run Setup Again` unconditionally with lazy `FirstRunSetupWindow` creation and automatic config rollback if the wizard is cancelled, preserving all existing accounts and instances.
- **Eliminated Recurring Window Cold Starts**: Disabled the obsolete 30-second FemtoVG-era `SecondaryWindowSet` idle eviction timer that destroyed all 29 hidden windows after inactivity, eliminating recurring cold starts and micro-stutters on Windows and Linux while preserving lazy first-open creation and `winit-software` memory efficiency.

## [0.1.9] - 2026-12-05

### Edit Instance Context Menus
- **Right-Click Context Menus**: Added shared `CrabMenuOverlay` context menus to **Mods** (`Enable`/`Disable`, `View Project`, `Open File Location`, `Delete`), **Texture Packs** and **Shader Packs** (`View Project`, `Open File Location`, `Rename`, `Delete`), **Worlds** (`Open Folder`, `Rename`, `Delete`), and **Servers** (`Edit Server`, `Copy Address`, `Delete`), respecting multi-selection, showing only applicable actions, reusing existing confirmation and input dialogs, and including `pt-BR` translations.

### CurseForge Integration
- **CurseForge Backend & Shared Provider Architecture**: Added independent CurseForge Core v1 client (`src/core/mods/curseforge.rs`) with pagination, filters, sorting, TTL caching, HTTP 429 backoff, HTML-to-Markdown descriptions, batch file resolution, SHA1 validation, and author distribution-restriction handling (official manual download URLs without bypassing restrictions).
- **Add Instance — CurseForge Modpacks**: Added CurseForge to the Add Instance sidebar with search, filters, sorting, version selection, `manifest.json` processing (Fabric/Forge/NeoForge/Quilt + overrides), and local CurseForge `.zip` import.
- **Content Downloaders (Mods, Resource Packs, Shaders)**: Added CurseForge as a provider alongside Modrinth with version/loader filtering, rich descriptions, required dependency resolution, multi-selection, installed detection, and provider metadata tracking.
- **API Key & Security**: Supports runtime `CURSEFORGE_API_KEY` (and optional compile-time `option_env!`) without committing or logging secrets; `.github/workflows/release.yml` is wired to `secrets.CURSEFORGE_API_KEY` gated by explicit `ENABLE_BUNDLED_CURSEFORGE_API_KEY=true`.

### Stability & UX Fixes
- **Windows Dropdown Positioning Fix**: Removed the obsolete `FloatingDropdownWindow` independent-window popup workaround that shifted dropdowns over their trigger fields on Windows, unifying Windows and Linux on `CrabDropdown`'s built-in `PopupWindow` with accurate below/above positioning.
- **Crab Local Skins (NeoForge 1.21.1 Crash Fix)**: Removed exclusive `URL.setURLStreamHandlerFactory` registration that conflicted with NeoForge's SecureJarHandler (`java.lang.Error: factory already defined`), replacing it with non-exclusive bytecode hooks on `sun.net.www.protocol.http(s).Handler`.
- **Crab Local Skins (Fabric 1.20.1 & 1.21.1 Fix)**: Eliminated direct `crab.localskins.*` class references from patched Authlib bytecode (using pure `java.base` `System.getProperties()` + `java.util.function.Function` dispatch), fixing `NoClassDefFoundError` under Fabric's `KnotClassLoader` that caused missing skins/capes on 1.20.1 Fabric and world-join crashes on 1.21.1 Fabric; recompiled `crab-local-skins.jar` and switched agent cache validation to byte-exact comparison.
- **Window Customization Removed**: Permanently removed the `Window Customization` tweak, JAR, settings option, translations, and build/workflow references so Minecraft uses its native window title and icon; existing `config.json` files remain fully compatible.
- **Dropdowns Selection Fix**: Fixed race conditions and lazy-evaluation issues in `CrabDropdown` and `FloatingDropdownWindow` that prevented selected options (such as themes) from applying reliably.
- **Instance Logs Word Wrap**: Enabled automatic word wrap for long lines in **Edit Instance → Logs** while preserving monospace formatting, colors, original copy/export output, and virtualized scrolling performance.
- **Content Downloaders Keyboard Auto-Scroll**: Added minimal auto-scroll and pagination trigger when navigating Mods, Texture Packs, and Shader Packs results with keyboard arrows without toggling download checkboxes.

### Crab Local Skins (Experimental)
- **Tweaks UI & pt-BR Localization**: Moved `Crab Local Skins (Experimental)` under the unified `Tweaks` (`Ajustes`) section directly below `Online fixes (experimental)` in both Global Settings and Edit Instance, and added full `pt-BR` translations for all Local Skins UI strings.
- **Compatibility & Fail-Safe Fixes**: Fixed classloader isolation (`KnotClassLoader` / `ModuleClassLoader`) and JPMS `IllegalAccessError` in Minecraft 1.21.1 (Fabric & NeoForge) by attaching the agent JAR to the Bootstrap ClassLoader and granting `com.mojang.authlib` JPMS module read access; added Authlib 4.x `getTextures(GameProfile, boolean)` support for Minecraft 1.20.1 (Vanilla/Fabric/Forge); added cape-only offline support and layered fail-safe guards that log and disable only failing hooks without crashing Minecraft.
- **Experimental Opt-In Setting**: Added `Crab Local Skins (Experimental)` (disabled by default, including on existing installations) to **Global Settings → Minecraft → Tweaks** and **Edit Instance → Settings → Tweaks** (respecting `Override Global Tweaks`, preserving saved skins/capes when off, remaining offline-only, and keeping priority over Legacy Fix).
- **Experimental Feature Warning Dialog**: Added `LocalSkinsWarningWindow` shown before opening Skin Manager for offline accounts when Local Skins is disabled, requiring explicit opt-in via checkbox before enabling globally and continuing.

## [0.1.8] - 2026-12-04

### Performance & Rendering
- **Default Software Renderer (`winit-software`) on Windows and Linux**: Crab Launcher now selects `winit-software` automatically at startup before creating any Slint window or component, significantly reducing RAM usage (~16.9 MB idle, ~19.6 MB with Skin Manager open on Windows) and eliminating secondary-window micro-stutters.
- **FemtoVG Fallback & `SLINT_BACKEND` Override**: `renderer-femtovg` remains compiled into all distribution formats and can be selected at any time via `SLINT_BACKEND=winit-femtovg`. The active renderer and its source (`default` or `SLINT_BACKEND`) are logged at startup.
- **Release Pipeline Validation**: Linux (`.tar.gz`, `.AppImage`) and Windows (Portable `.zip`, Installer `.exe`) smoke tests now verify default `winit-software` startup without requiring `SLINT_BACKEND`.

### UI & Bug Fixes
- Widened Appearance dropdowns (`Theme`, `Icons`, `Fonts`) uniformly, fixed label truncation, improved Import filter/error feedback, and persisted preferences reliably.
- Fixed regression preventing selection of the `Default` icon in Select Icon.
- Fixed vertical alignment of inline group renaming in group headers.
- Added Screenshots context menu (`Open`, `Open Folder`, `Rename`, `Delete`), inline renaming (`F2`), and delete confirmation dialog.
- Added smooth snap animation (`170ms`, `ease-out`) when dragging and dropping instances between groups (instant when special effects are disabled).
