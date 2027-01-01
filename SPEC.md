# APVM — Specification (`SPEC.md`)

**Project:** APVM (Android Package Virtualization / Direct Runner for Windows)  
**Location:** `G:\Users\Admin\Desktop\apvm`  
**Status:** Draft Plan — Awaiting Review & Decision Sign-off  
**Target Host Baseline:** Windows 10 Pro (`10.0.19045`, 64-bit), Intel Core i3-4005U (2C/4T, VT-x enabled), **3.93 GB RAM (~2.5 GB free)**, Intel HD Graphics 4400 (DirectX 11).

---

## 1. Problem Statement & Goals

Existing ways to run `.apk` files on Windows fail on low-RAM machines:
- **WSA / WSL2:** Requires WSL2 / Virtual Machine Platform, 4–8 GB RAM overhead, discontinued by Microsoft.
- **BlueStacks / Nox / LDPlayer:** Heavy VirtualBox/Hyper-V VM (~1.5–3 GB RAM), bloated installers, ads.
- **Android Studio Emulator (AVD):** Full QEMU + multi-GB SDK/image, unusable comfortably on 4 GB RAM.

### Core Goals
1. **Zero WSL:** Never require installing or enabling WSL/WSL2 or Ubuntu.
2. **Ultra-Low RAM:** Target **~15–25 MB** idle (launcher/library) and **~40–150 MB** running standard Tier 1 APKs.
3. **Minimal Dependencies / Portable:** Single portable folder centered on a native **Rust + Win32** executable (`apvm.exe`), compiled with the already-installed toolchain (`rustc 1.100.1` + MSVC `14.52`).
4. **Honest Compatibility Triage:** Instant pre-flight APK analysis (`apvm inspect`) that tells the user *before launch* whether an APK runs natively (Tier 1), via WebView2, via an optional MicroVM fallback (Tier 2), or is unsupported.
5. **Clean Per-App Sandbox & Desktop UX:** Drag-and-drop APK install, isolated app storage, extracted `.ico` desktop shortcuts, clean one-click uninstall.

### Non-Goals (Explicit Scope Boundaries)
- **Not** a full reimplementation of Android 14 (no Play Services, no Play Integrity / banking Strong attestation, no DRM/Widevine).
- **Not** targeting heavy 3D ARM64 Unity/Unreal games inside the Tier 1 pure-native shim (those require Tier 2 MicroVM or a real phone).
- **No** ads, telemetry, background daemons, or system-wide registry bloat.

---

## 2. Dual-Tier Architecture

```text
                        ┌──────────────────────────────────┐
                        │   apvm.exe  (Win32 + CLI/GUI)    │
                        │   Portable Library (~15-25 MB)   │
                        └────────────────┬─────────────────┘
                                         │
                        ┌────────────────▼─────────────────┐
                        │   apvm-apk: Pre-Flight Analyzer  │
                        │   ZIP / AXML / ARSC / DEX / ABI  │
                        │   Engine & Compatibility Scorer  │
                        └──────┬───────────────────┬───────┘
                               │                   │
          ┌────────────────────▼─────┐     ┌───────▼─────────────────────┐
          │ TIER 1: Direct Native    │     │ TIER 2 (Optional Fallback): │
          │ Runtime (ZERO VM, <150MB)│     │ Portable WHPX/QEMU MicroVM  │
          │                          │     │ (ZERO WSL, 512-768 MB max)  │
          │ • apvm-dex: Dalvik/DEX   │     │ • Stripped headless AOSP    │
          │   bytecode VM (Rust)     │     │   x86_64 guest (no bloat)   │
          │ • apvm-fw: Core Android  │     │ • Auto-stops when closed    │
          │   & Java API shims       │     │   (0 MB idle RAM)           │
          │ • apvm-ui: Direct2D /    │     │ • Single-window framebuffer │
          │   Win32 View renderer    │     │   bridge to Win32 host      │
          │ • WebView2 for HTML/JS   │     │ • For NDK/Compose/heavy     │
          │   & Cordova/hybrid APKs  │     │   non-Tier-1 apps           │
          │ • rusqlite + WinHTTP     │     │                             │
          └──────────────────────────┘     └─────────────────────────────┘
```

### Why Rust + Pure Win32 / Direct2D
- **Already installed:** `rustc 1.100.1`, `cargo 1.100.1`, `cl.exe 14.52`, `79.3 GB` free on `G:\`.
- **Tiny footprint:** Static native binary (~5–15 MB release), zero GC pauses, deterministic memory caps.
- **Hardware-accelerated even on Intel HD 4400:** Direct2D + DirectWrite + Win32 controls use minimal RAM vs Electron/Tauri/Chromium shells.
- **Built-in WebView2 (Edge):** Windows 10/11 already ships WebView2, enabling **Cordova / Capacitor / PWA / WebView-heavy APKs** at low extra cost without bundling Chromium.

---

## 3. Target Workspace Layout (Cargo Workspace)

```text
G:\Users\Admin\Desktop\apvm\
├── SPEC.md                 # This specification
├── ROADMAP.md              # Phased delivery plan
├── TASKS.md                # Actionable task checklist & validation gates
├── Cargo.toml              # Workspace manifest (added in Phase 0)
├── crates/
│   ├── apvm-apk/           # ZIP/APK reader, AXML, ARSC, manifest, cert, compat analyzer
│   ├── apvm-dex/           # DEX parser, verifier, opcode decoder, string/type/method pools
│   ├── apvm-vm/            # Dalvik register interpreter (Tier 1 MVP), GC/heap cap, native bridge
│   ├── apvm-fw/            # Java stdlib + Android SDK shims (Activity, Intent, Bundle, SQLite, Prefs, HTTP)
│   ├── apvm-ui/            # Layout XML inflator + Win32/Direct2D/DirectWrite + WebView2 host
│   ├── apvm-sandbox/       # Per-app dirs, permissions config, icon (.ico) export, shortcut creator
│   ├── apvm-vmhost/        # Optional Tier 2 WHPX/QEMU portable MicroVM controller (Phase 5)
│   └── apvm-app/           # Main binary: CLI (`inspect`, `install`, `run`, `list`, `remove`) + Win32 GUI
├── data/                   # Portable runtime data (gitignored)
│   ├── apps/<pkg>/         # Extracted APK, sandbox files/, shared_prefs/, databases/, icon.ico
│   └── config.toml         # Global RAM limit, default DPI, theme, backend prefs
└── tests/
    └── fixtures/           # Minimal synthetic test APKs (HelloWorld, Counter, SQLite, WebView)
```

---

## 4. RAM, Disk & Performance Budgets

| Mode | RAM Target (Hard Ceiling) | Startup Target | Disk Footprint |
|---|---|---|---|
| **CLI (`apvm inspect`)** | < 15 MB | < 200 ms | ~5–10 MB binary |
| **Library GUI (idle)** | **≤ 25 MB** | < 500 ms | + minimal metadata |
| **Tier 1 WebView/Hybrid APK** | **≤ 120–180 MB** *(shared WebView2)* | < 1.5 s | Per-app APK size |
| **Tier 1 Pure XML/Java APK** | **≤ 40–100 MB** | < 1.0 s | Per-app APK size |
| **Tier 2 MicroVM (optional)** | **512–768 MB** *(0 MB when idle)* | 10–25 s (cold) | ~1.2–2.0 GB sparse image |

---

## 5. Compatibility Classification Matrix

`apvm inspect <file.apk>` assigns one of four verdicts:

| Verdict | Criteria | Execution Path |
|---|---|---|
| **A — Native Direct (Best)** | Pure Java/Kotlin, XML Views, minimal/no NDK `.so`, no GMS | Tier 1 (`apvm-vm` + `apvm-ui`) |
| **B — Hybrid WebView** | Cordova / Capacitor / WebView-centric APK, no hard NDK/GMS | Tier 1 (`apvm-ui` + Edge WebView2) |
| **C — MicroVM Fallback** | Jetpack Compose, Flutter, Unity, heavy `x86_64`/NDK `.so` | Tier 2 (if enabled) |
| **D — Unsupported** | Play Integrity / hardware attestation banking apps, Widevine DRM, ARM64-only heavy games on i3-4005U | Report clear reason; do not crash |

---

## 6. Security & Reliability Guardrails

- **Per-app filesystem sandbox:** Redirect Android `/data/data/<pkg>/files`, `cache`, `shared_prefs`, `databases`, and `/sdcard/` reads/writes strictly under `data/apps/<pkg>/` with path-traversal protection (`..` canonicalization).
- **Network permission gate:** Enforce `INTERNET` manifest permission and allow per-app offline toggle.
- **No arbitrary Win32 access:** Dalvik guest code can only call explicitly registered shim APIs—never raw `LoadLibrary`/`CreateProcess` on Windows.
- **Memory guard:** Configurable per-app Dalvik heap cap (default **64 MB** on 4 GB hosts) with clean OOM dialog instead of crashing Windows.
- **Strict verification:** Each phase ships with synthetic fixture tests and real-APK smoke tests measured for RSS memory via PowerShell.

---

## 7. Open Architectural Decisions (Resolve Before Phase 1/2)

1. **Tier 1 Execution Engine:**
   - **(Recommended) Pure-Rust Dalvik Register VM (`apvm-vm`):** Zero Java install, ~30–100 MB RAM, full sandboxing control, ideal for 4 GB laptops. Trade-off: Java stdlib shims must be grown incrementally.
   - **Alternative — Embedded Portable Mini-JVM (DEX → JAR):** Broader `java.*` compatibility sooner, but ~100–200 MB RAM + ~50–80 MB extra download.
2. **Primary First Target APKs:**
   - Which real APKs matter most first? (e.g., **simple utility/reader/ebook APKs**, **WebView/HTML5 apps**, **Android games**, or **general Play Store APKs**?) This determines whether we prioritize XML Views, WebView2 bridge, or Tier 2 MicroVM first.
3. **Include Tier 2 MicroVM Fallback in Scope?**
   - Confirm whether to keep **Tier 2** strictly as a late optional Phase 5 (requires checking if `HypervisorPlatform` is enabled as Admin on this Windows 10 Pro host).
4. **UI Toolkit for APVM's Own Library Window:**
   - **(Recommended) Pure Win32 API** (`windows` crate): ~10–15 MB RAM, instant startup, zero runtime bloat.
   - Alternative: `egui` / `eframe` (faster layout code, slightly higher ~35–55 MB RAM + GPU usage).
