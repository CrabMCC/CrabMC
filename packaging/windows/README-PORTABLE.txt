CrabMC — Portable Edition (Windows x64)
==============================================

How to Run
----------
1. Extract this entire archive to any writable folder (for example, C:\Games\CrabLauncher).
2. Run crabmc.exe.

Portable Data Storage
---------------------
Because `portable.txt` is located next to `crabmc.exe`, CrabMC
runs in portable mode and stores your settings, instances, worlds, mods,
themes, Java runtimes, and cache inside the `data\` folder next to the executable.

Microsoft account refresh tokens are still stored securely in the Windows
Credential Manager (never in plaintext files).

Manual Updates
--------------
To update CrabMC manually while keeping all your data:
1. Close CrabMC.
2. Extract the new portable release into the same folder, replacing
   `crabmc.exe` and documentation files.
3. Do NOT delete the `data\` folder or `portable.txt`.
4. Launch CrabMC again — all instances, settings, and accounts remain intact.

Windows SmartScreen Notice
--------------------------
Early alpha builds are not digitally code-signed yet. If Windows SmartScreen
displays a warning on first run, verify the SHA-256 checksum from the official
GitHub Release page before choosing "More info" -> "Run anyway".
