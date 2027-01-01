APVM v0.1.0 — Ultra-Light Zero-WSL Android APK & Game Runner (Windows x64)
=========================================================================

Quick Start
-----------
Double-click `apvm.exe` to open the APVM Library GUI
(zero console window, ~10–12 MB idle RAM, 100% portable, zero WSL required).

On first run, APVM asks whether you want to:
  1) Download all portable game engine runners now (~419 MB total), OR
  2) Download engines automatically only when an app requires one (On-Demand).

Supported Package Formats
-------------------------
  • .apk   Standard Android Package
  • .xapk  APKPure Split APK + OBB expansion bundle
  • .apks  SAI / Bundletool Split APK set
  • .apkm  APKMirror Split APK bundle

What APVM Can Run
-----------------
- Tier A (Native Direct, Zero VM): Pure Java/Kotlin Android XML Views apps
  (built-in pure-Rust Dalvik VM, winsqlite3 SQLite, JSON SharedPreferences).
- Tier B (Hybrid WebView2): HTML5 / Cordova / Capacitor / RPG Maker MV & MZ /
  Construct / Phaser / PixiJS / GDevelop / Three.js / PlayCanvas / TyranoScript
  launched in an isolated Edge `--app` window.
- Visual Novels (Ren'Py 7 & 8 — Native PC Bridge, Zero VM):
  Detects `script_version.txt` / `bytecode-*.rpyb`, extracts `assets/x-game/`,
  and launches natively via portable Ren'Py 7/8 SDK!
- Godot 3 & 4 Games (Native PC Bridge, Zero VM):
  Detects & extracts `.pck` or `project.binary` and launches via portable Godot 3/4!
- LÖVE2D Games (Native PC Bridge, Zero VM):
  Detects & extracts `.love` archives and launches via portable LÖVE2D 11.5!
- Tier C / D (Unity Mono/IL2CPP, Unreal, Flutter, Adobe AIR, Solar2D, SDL2,
  Clickteam Fusion, MonoGame, EasyRPG, Play Integrity):
  Detects exact engines & ABIs honestly; optional Tier 2 QEMU + Android-x86
  9.0-r2 Lite ISO (`vm-setup`) available for x86_64/compatible workloads.

UI Modes & Features (every control has a clear hover tooltip)
-------------------------------------------------------------
- Easy Mode (Novice): Simple 6-button bar (+ Add App / Game, Play, Details,
  Remove, Settings, Advanced Mode) with plain-English compatibility labels.
- Advanced Mode: Full 2-row toolbar (+ Install APK/XAPK, Launch, Info,
  Shortcut, Data Folder, Toggle Net, Backup, Remove | Engines / Deps, WHPX / VM,
  Settings, View Log, Easy Mode, Refresh).
- Non-Blocking Progress Bar + Verbose Mode: Large APK/XAPK installs and engine
  downloads run in background threads with a live progress bar and a togglable
  `Verbose: OFF/ON` log console at the bottom.
- Settings & Customisation: System/Dark/Light/Midnight/High-Contrast themes,
  Easy/Advanced mode, Dependency Policy, Dalvik Heap Cap, Network Default,
  and per-user `.apk`/`.xapk` file associations (saved in `data/config.json`).

Useful CLI Commands
-------------------
  apvm                                 Open Library GUI
  apvm install <file.apk|xapk>         Install package into data\apps\
  apvm list                            List installed apps
  apvm run <file.apk | package>        Launch app [--heap-mb N] [--microvm]
  apvm inspect <file.apk|xapk> [--json] Analyze manifest, ABIs, engines, Tier
  apvm extract-renpy <file.apk>        Extract Ren'Py assets/x-game/ to sandbox
  apvm engines                         Show portable engine runner status
  apvm engine-setup <renpy7|renpy8|godot3|godot4|love2d|all>
  apvm vm-status                       Probe VT-x, OS build, WHPX, QEMU, ISO
  apvm vm-enable-whpx                  Enable HypervisorPlatform (elevated, NO WSL)
  apvm vm-setup [--qemu] [--android]   Download QEMU & Android-x86 9.0-r2 ISO
  apvm dump <file.apk> [--layout N] [--dex C[#m]] [--extract-icon out.png]
  apvm preview <file.apk> [--layout N] [--web]
  apvm run-headless <file.apk>         Run Activity.onCreate in Tier 1 VM
  apvm shortcut <package>              Create Desktop .lnk shortcut
  apvm remove <package>                Uninstall app & sandbox data
