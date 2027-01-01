# APVM — Roadmap (`ROADMAP.md`)

**Objective:** Build a zero-WSL, ultra-low-RAM, portable Windows APK runner tuned for 4 GB RAM laptops (`i3-4005U` baseline).  
**Rule:** Each phase ends with a runnable build, automated tests, and measured RAM usage before moving to the next phase.

---

## Phase 0 — Workspace Scaffold & Pre-Flight APK Analyzer *(MVP Day 1)*
- **Goal:** Create the Rust Cargo workspace and deliver a fast CLI tool `apvm inspect <file.apk>` that decodes any APK's manifest, resources summary, ABIs, permissions, UI framework, GMS/Play Integrity flags, and assigns a Tier A/B/C/D compatibility verdict.
- **Target RAM:** < 15 MB | **Runtime:** < 200 ms per APK.
- **Exit Gate:** Accurately inspects synthetic test APKs + real sample APKs (e.g., from `G:\Users\Admin\Desktop\samsung\backup_SM-G955F_2026-12-20\apks\`) with zero panics.

## Phase 1 — Binary Resource & DEX Decoders (`apvm-apk` + `apvm-dex`)
- **Goal:** Full read support for:
  - **AXML** (`AndroidManifest.xml`, `res/layout/*.xml`)
  - **ARSC** (`resources.arsc`: strings, colors, dimens, drawables, styles, app icon)
  - **DEX** (`classes.dex`, multi-dex: headers, string/type/proto/field/method tables, class defs, Dalvik bytecode disassembler)
- **Exit Gate:** `apvm dump <file.apk>` prints decoded manifest, XML layouts, resolved resource strings/icon PNG, and disassembled `MainActivity.onCreate` bytecode.

## Phase 2 — Minimal Dalvik VM & Core Java/Android Shims (`apvm-vm` + `apvm-fw`)
- **Goal:** Execute real Dalvik bytecode safely inside a memory-capped pure-Rust register VM with:
  - Core Dalvik opcodes (const, move, invoke, iget/iput, sget/sput, arithmetic, branch, array, exception handling, check-cast, instance-of).
  - Core Java stdlib subset (`Object`, `String`, `StringBuilder`, `Math`, `ArrayList`, `HashMap`, `File`, exceptions, `Runnable`).
  - Core Android shims (`Context`, `Activity`, `Intent`, `Bundle`, `Log`, `SharedPreferences`, `SQLiteDatabase` via bundled SQLite, `AssetManager`, `Resources`, `Toast`).
- **Target RAM:** < 40 MB running headless fixture APKs.
- **Exit Gate:** Headless `HelloActivity` + `Counter` + `SharedPreferences` + `SQLite` fixture APKs execute `onCreate` → button callback → state persistence on disk cleanly.

## Phase 3 — Native Win32 / Direct2D UI & WebView2 Host (`apvm-ui`)
- **Goal:** Render Android `res/layout/*.xml` directly on Windows using native Win32 + Direct2D/DirectWrite (plus Edge WebView2 for HTML/Cordova/hybrid APKs):
  - Containers: `LinearLayout`, `FrameLayout`, `RelativeLayout`, `ScrollView`, basic `ConstraintLayout` fallback.
  - Widgets: `TextView`, `EditText`, `Button`, `ImageView`, `CheckBox`, `Switch`, `ProgressBar`, `ListView`.
  - Input mapping: mouse → `MotionEvent`, keyboard → `KeyEvent`, scroll wheel, Back button (`Esc` / titlebar).
  - **WebView2 Bridge:** Load `assets/www/` or `loadUrl` / `JavascriptInterface` directly in a low-RAM WebView2 window for Tier B hybrid APKs (gives instant wins for reader/tool/web-wrapped APKs!).
- **Target RAM:** ≤ 100 MB (native XML), ≤ 180 MB (WebView2).
- **Exit Gate:** Real simple utility APK opens in a native resizable Windows window, accepts clicks/text input, persists data across restart, and stays within RAM budget.

## Phase 4 — Portable App Library GUI, Sandboxing & Desktop Shortcuts (`apvm-sandbox` + `apvm-app`)
- **Goal:** Turn APVM into a polished daily-driver Windows desktop app:
  - Pure Win32 Library UI (`≤ 25 MB` idle): drag-and-drop `.apk` install, icon grid, compatibility badge, live RAM indicator, Run / Shortcut / Data Folder / Uninstall buttons.
  - Sandbox enforcement (path traversal guard, per-app `INTERNET` toggle, Dalvik heap cap).
  - `.ico` icon conversion from APK adaptive/PNG icons + Windows `.lnk` desktop shortcut creation + optional `.apk` file association script (reversible).
  - Clean single-folder portable release (`apvm-portable-win64.zip`).
- **Exit Gate:** Fresh copy of the portable folder installs, creates a shortcut, runs, persists data, and cleanly uninstalls a Tier A and Tier B APK with zero external installs required.

## Phase 5 — Optional Tier 2 Zero-WSL MicroVM Fallback (`apvm-vmhost`)
- **Goal:** Provide an opt-in fallback backend (no WSL, no BlueStacks) for apps that cannot run in Tier 1 (Jetpack Compose, NDK, heavy UI).
- **Prerequisite Check (requires Admin):** Verify `HypervisorPlatform` (WHPX) availability on the host before starting Phase 5.
- **Design:** Portable QEMU/WHPX + stripped headless Android-x86_64 guest capped at **512–768 MB RAM**, auto-shutdown on last window close (**0 MB idle RAM**), seamless single-window framebuffer bridge.
- **Honest Caveat:** On a 4 GB `i3-4005U`, Tier 2 supports strictly **1 app at a time** and ARM64-only heavy games remain impractical without fast hardware.
