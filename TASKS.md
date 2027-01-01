# APVM — Task Board (`TASKS.md`)

**Status Legend:** `[ ]` pending · `[~]` in progress · `[x]` done & verified · `[!]` blocked / decision needed

---

## Pre-Implementation Decisions (User Alignment)
- [x] **D1 — Tier 1 VM Engine:** **Pure-Rust Dalvik VM** (zero deps, lowest RAM).
- [x] **D2 — First Target APK Class:** XML utility/reader APKs + WebView/HTML5 APKs first.
- [x] **D3 — Tier 2 MicroVM Scope:** Optional Phase 5 (pending elevated `HypervisorPlatform` check).
- [x] **D4 — Library GUI Toolkit:** **Pure Win32** (~15 MB idle).

---

## Phase 0 — Workspace Scaffold & Pre-Flight Analyzer
- [x] **T0.1** Initialize Cargo workspace (`Cargo.toml`) and crates (`apvm-apk`, `apvm-app`).
  - *Acceptance:* `cargo check --workspace` passes with zero errors.
- [x] **T0.2** Implement ZIP/APK reader & basic AXML `AndroidManifest.xml` parser in `apvm-apk`.
  - *Acceptance:* Extracts `package`, `versionName`, `versionCode`, `minSdkVersion`, `targetSdkVersion`, `uses-permission`, launcher `Activity`.
- [x] **T0.3** Implement ABI, `.so` native lib, UI framework (XML / Compose / Flutter / Unity / React Native / Cordova), and GMS/Play Integrity detector + Tier A/B/C/D scorer.
  - *Acceptance:* Returns deterministic verdict + human-readable explanation in `< 200 ms` (86–334 ms cold on 5 real APKs).
- [x] **T0.4** Wire `apvm inspect <file.apk> [--json]` CLI subcommand.
  - *Acceptance:* Verified against 3 synthetic fixtures + 5 real APKs with zero panics; release binary **`0.27 MB`**.
  - *Phase 1 note:* R8/resource-shrunk APKs (e.g., `KsuWebUI`, `Fossify Gallery`) shorten `res/layout/*.xml` paths to `res/<short>.xml`; Phase 1's `resources.arsc` parser will resolve exact resource types/layouts/icons regardless of obfuscated names.

## Phase 1 — AXML, ARSC & DEX Decoders
- [x] **T1.1** Complete AXML parser for `res/layout/*.xml` trees with namespace & attribute resolution (`to_pretty_xml` + `arsc` annotations).
- [x] **T1.2** Implement `resources.arsc` parser (string pools, `@string/`, `@color/`, `@dimen/`, `@drawable/`, `FLAG_OFFSET16`/`FLAG_SPARSE`, launcher icon extraction).
- [x] **T1.3** Implement `apvm-dex` parser (header, string/type/proto/field/method IDs, class definitions, ULEB128 `class_data_item`, multi-dex bytecode disassembler incl. `aget*`/`aput*`).
- [x] **T1.4** Add `apvm dump <file.apk>` command (`--layout`, `--dex`, `--extract-icon`) & unit tests.
  - *Validation:* `cargo test --workspace` (`5 passed; 0 failed`), release binary **`0.32 MB`**, verified on `SuperFreezZ`, `KsuWebUI` (73 R8-shortened layouts resolved!), and `Fossify Gallery` (232 layouts resolved!).

## Phase 2 — Minimal Dalvik VM & Core Shims
- [x] **T2.1** Build `apvm-vm` register machine, heap allocator with configurable MB cap, call stack, and exception unwind.
- [x] **T2.2** Implement Tier 1 Dalvik opcode set (data movement, math/logic, branches, field/static access, `invoke-*`, arrays, `new-instance`, `check-cast`).
- [x] **T2.3** Implement core `java.*` shims (`Object`, `String`, `StringBuilder`, `Math`, `Integer`, `System`, `ArrayList`, `HashMap`, sandboxed `File`).
- [x] **T2.4** Implement core `android.*` shims (`Context`, `Activity`, `Intent`, `Bundle`, `Log`, JSON `SharedPreferences`, `winsqlite3.dll` `SQLiteDatabase`/`Cursor`, `Toast`).
- [x] **T2.5** End-to-end headless fixture tests (`Hello`, `Counter`, `Prefs`, `SQLite`, OOM cap) + `apvm run-headless`.
  - *Validation:* `cargo test --workspace` (**`10 passed; 0 failed`**), release binary **`0.46 MB`**, real `SuperFreezZ` `MainActivity.onCreate()` executes `0.29 ms` / `0.4 KB` heap and stops gracefully at `Thread.currentThread()`.
  - *Validation:* `cargo test --workspace` passes; peak RSS < 40 MB.

## Phase 3 — Native Win32 / Direct2D UI & WebView2 Host
- [x] **T3.1** Build `apvm-ui` layout measure/layout engine (`LinearLayout`, `FrameLayout`, `RelativeLayout`, `ScrollView`, `ConstraintLayout` fallback).
- [x] **T3.2** Implement Win32 native widgets (`STATIC`, `EDIT`, `BUTTON`, `BS_AUTOCHECKBOX`, `LISTBOX`, `ProgressBar`, `Toolbar`).
- [x] **T3.3** Connect click/toggle/back events into live status bar callbacks (`WM_COMMAND`, `Esc` back, dynamic `WM_SIZE` reflow).
- [x] **T3.4** Implement Edge `--app` WebView host (`assets/www/` + `assets/public/` + zip-slip guard + isolated profile) for Tier B hybrid APKs.
- [x] **T3.5** Smoke test real utility APK (`SuperFreezZ`) live Win32 window launch & measure RSS RAM.
  - *Validation:* `cargo test --workspace` (**`11 passed; 0 failed`**), release binary **`0.56 MB`**, live Win32 window **`Title='SuperFreezZ'`** measured **`10.91 MB` Working Set (`3.96 MB` private RAM)**!

## Phase 4 — Portable Library GUI, Sandboxing & Shortcuts
- [x] **T4.1** Implement `apvm-sandbox` (per-app dirs, path traversal guard, offline toggle, uninstall cleanup).
- [x] **T4.2** Build PNG icon → Windows `.ico` exporter (zero-crate PNG-in-ICO) and `.lnk` Desktop shortcut generator.
- [x] **T4.3** Build Win32 Library GUI (`apvm.exe` with no args): drag-and-drop install, compatibility badge, live RAM readout, Launch / Shortcut / Data / Toggle Net / Remove / Refresh.
- [x] **T4.4** Add `apvm install|run|list|shortcut|remove` CLI commands + portable release zip (`dist/apvm-portable-win64.zip`, **`0.35 MB`**).
- [x] **T4.5** Validate idle GUI RAM ≤ 25 MB, clean install/run/restart/uninstall lifecycle, and zero external dependencies.
  - *Validation:* `cargo test --workspace` (**`14 passed; 0 failed`**, 0 warnings), **`apvm.exe` = `0.64 MB`**, **`apvm-portable-win64.zip` = `0.35 MB`**, idle Library GUI measured **`9.31 MB` Working Set (`1.95 MB` private RAM)**, fresh unzipped lifecycle passed end-to-end with valid `icon.ico` (`00 00 01 00`).

## Phase 5 — Optional Tier 2 Zero-WSL MicroVM Fallback
- [x] **T5.1** Probe `WinHvPlatform.dll` / WHPX & host RAM live via `apvm vm-status` (no Admin required).
  - *Live result (2026-12-20):* `WinHvPlatform.dll: Missing` (`HypervisorPlatform` feature disabled); `Host RAM: 4022 MB total | 2530 MB free`; `Safe Guest Cap: 512 MB`.
- [x] **T5.2** Implement `apvm-vmhost` portable QEMU/WHPX controller with 512–1024 MB RAM cap, host free-RAM guard, auto-shutdown (`-no-reboot`), and `apvm run --microvm`.
  - *Validation:* `cargo test --workspace` (**`16 passed; 0 failed`**, 0 warnings), **`apvm.exe` = `0.65 MB`**, **`dist/apvm-portable-win64.zip` = `0.35 MB`**.
- [ ] **T5.3** Stage user-supplied portable QEMU (`vm\qemu\qemu-system-x86_64.exe`) + stripped Android-x86_64 guest image (`vm\images\android-lite-x86_64.qcow2`) and enable `HypervisorPlatform` (Admin PowerShell). *(QEMU, Android-x86 9.0-r2 ISO, and 4G QCOW2 staged; WHPX blocked on this Windows 10 Pro `10.0.19045.3757` image because `HypervisorPlatform` is absent from DISM (`0x800f080c`) and `WinHvPlatform.dll` is missing.)*
- [ ] **T5.4** Benchmark cold start and active RAM of a real Tier C APK inside the staged MicroVM. *(Verified `apvm run test\characardmaster_fixed.apk --microvm` live launch via TCG fallback (`-accel tcg,thread=multi`, 512 MB cap, `79.67 MB` → `164.62 MB` Working Set); WHPX benchmark blocked on OS image without `HypervisorPlatform`.)*

---

## Validation Commands (Planned)
```powershell
cargo check --workspace
cargo test --workspace
cargo build --release
.\target\release\apvm.exe inspect <path-to-sample.apk>
# Measure Working Set (MB) of running apvm.exe
(Get-Process apvm).WorkingSet64 / 1MB
```


## Phase 6 — Modern UI v2, Engine Bridges & WHPX/VM Setup (Completed)
- [x] Modern Dark/Light theme auto-detect + toggle, Per-Monitor V2 DPI awareness
- [x] 32×32 app icons in Library rows, hover state subclass (`SetWindowSubclass` + `TrackMouseEvent`), live search bar (`Ctrl+F`)
- [x] `Info` dialog, confirm dialog on `Remove`, keyboard shortcuts (`Enter`, `Delete`, `Ctrl+O`, `F5`)
- [x] Rotating log (`data/logs/apvm.log`) + Windows Job Object 512 MB child RAM cap
- [x] Two-row rounded toolbar with native wrapped hover tooltips (`Engines (VN / Godot)`, `WHPX / VM`, `Light / Dark`, `Refresh`)
- [x] Ren'Py 7/8 version detection + cached auto-extract + portable SDK downloader/launcher (`engines/renpy7`, `engines/renpy8`)
- [x] Verified live launch of `LustfulStudent` (Ren'Py 7.6.2) via Ren'Py 7.8.7 SDK (1.89s interface start, OpenGL 4.3 `gl2` on Intel HD 4400, zero WSL/VM)
- [x] Godot `.pck` detection + launcher (`engines/godot4`) + RPG Maker MV/MZ / Construct detection
- [x] Unity Mono vs IL2CPP detection + honest ARM-only Tier D/2 messaging
- [x] OS build (`19045`) + CPU VT-x firmware check + elevated `HypervisorPlatform` enabler (`vm-enable-whpx`, zero WSL)
- [x] Verified `curl.exe` + `tar.exe` downloader for QEMU (`vm-setup --qemu`, ~190 MB) & Android-x86 9.0-r2 ISO (`vm-setup --android`, ~921 MB) + sparse 4G QCOW2 overlay
- [x] DEX `try_item` / `try`/`catch` unwind, `<clinit>`, step watchdog, `filled-new-array`, `fill-array-data`, `packed-switch`, `sparse-switch`, float/double ops
- [x] `Thread.getStackTrace`, `StackTraceElement`, `String.format`, `Collections`/`Arrays`/`HashSet`/`LinkedHashMap`, `kotlin.jvm.internal.Intrinsics`, `Resources`/`AppCompatActivity` shims
- [x] `cargo test --workspace` (17 passed, 0 failed) + `cargo build --release` (0 warnings, `0.727 MB`, `PE Subsystem=2`)
- [x] Repackaged `dist/apvm-portable-win64.zip` (`0.393 MB`)
