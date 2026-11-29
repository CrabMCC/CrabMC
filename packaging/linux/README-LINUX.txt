Crab Launcher — Linux x86_64 Archive
====================================

How to Run
----------
1. Extract this archive to any folder (for example, ~/.local/opt/crab-launcher).
2. Run ./crab-launcher

Optional Desktop Integration
----------------------------
Run ./install-desktop.sh to register Crab Launcher's .desktop launcher entry,
AppStream metadata, and icons under ~/.local/share (no root permissions needed).

Runtime Libraries
-----------------
Most Linux desktop distributions already include these libraries by default:
- fontconfig, dbus, libxkbcommon (and libxkbcommon-x11 on X11/XWayland), OpenGL/EGL.

Data Storage & Manual Updates
-----------------------------
By default, Crab Launcher follows the XDG Base Directory specification:
- Config: ~/.config/crab
- Data (instances, worlds, mods, themes, runtimes): ~/.local/share/crab
- Cache: ~/.cache/crab

To update manually, simply replace the extracted Crab Launcher folder with the
new release — all instances, accounts, and settings in your XDG directories are
automatically preserved.

Optional Portable Mode
----------------------
If you create an empty file named `portable.txt` next to `crab-launcher`,
Crab Launcher will store all data inside `./data/` next to the binary instead.
