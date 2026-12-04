# Changelog

All notable changes to Crab Launcher are documented in this file.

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
