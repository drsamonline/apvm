# APVM — Exhaustive Enhancements Backlog (`ENHANCEMENTS.md`)

Prioritized list of high-impact enhancements beyond **v0.1.0**, grouped by subsystem.

---

## Status Update (Completed in This Build)
The following items from this backlog are now **implemented & verified**:
- **UI:** Real 32×32 app icons in Library rows, hover state tracking (`SetWindowSubclass` + `TrackMouseEvent`), live search/filter bar (`Ctrl+F`), Windows Light/Dark auto-detect + toggle, Per-Monitor V2 DPI awareness, `Info` details dialog, confirm dialog on `Remove`, keyboard shortcuts (`Enter`, `Delete`, `Ctrl+O`, `F5`, `Ctrl+F`), two-row rounded toolbar with hover tooltips, rotating log (`data/logs/apvm.log`).
- **Engine Bridges:** Ren'Py 7/8 exact version detection + cached auto-extract + one-click portable SDK downloader/launcher (`engines/renpy7`, `engines/renpy8`); Godot `.pck` detection + launcher (`engines/godot4`); RPG Maker MV/MZ & Construct HTML5 detection; Unity Mono vs IL2CPP detection.
- **Tier 2 / WHPX:** OS build + CPU VT-x firmware check, one-click elevated `HypervisorPlatform` enabler (`vm-enable-whpx`, zero WSL), verified built-in `curl.exe` + `tar.exe` downloader for portable QEMU (`vm-setup --qemu`, ~190 MB) and Android-x86 9.0-r2 x86_64 ISO (`vm-setup --android`, ~921 MB) + sparse 4G `android-lite-x86_64.qcow2`, ISO+QCOW2 QEMU boot support, Windows Job Object 512 MB child RAM cap.
- **VM & Framework:** DEX `try_item` / `encoded_catch_handler_list` parsing + `try`/`catch` unwind, `<clinit>` auto-invocation, step watchdog, `filled-new-array`, `fill-array-data`, `packed-switch`, `sparse-switch`, float/double binary ops, `monitor-enter`/`exit`, `Thread.getStackTrace` + `StackTraceElement`, `String.format`, `Collections`/`Arrays`/`HashSet`/`LinkedHashMap`, `kotlin.jvm.internal.Intrinsics`, `Resources`/`AppCompatActivity` convenience shims.

---

## 1. Modern UI & Desktop Experience (`apvm-ui`)
- **App Icons in Library Rows:** Decode `icon.ico` / `icon.png` / `icon.webp` and render actual crisp 32×32 app icons beside each Tier pill in the owner-drawn listbox.
- **Hover State Tracking (`TrackMouseEvent` + `WM_MOUSEMOVE`):** Add smooth lighter hover tint on rounded buttons and listbox rows (currently press/focus states are highlighted).
- **Search & Filter Bar:** Instant filter box above the listbox (search by label, package name, or Tier `A`/`B`/`C`/`D`).
- **Light / Dark / System Theme Toggle:** Read `AppsUseLightTheme` from `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize` and follow Windows automatically.
- **Per-Monitor DPI Scaling (`SetProcessDpiAwarenessContext`):** Crisp rendering on 125%–200% displays.
- **Drag-and-Drop Visual Highlight:** Dashed accent border while dragging `.apk` files over the window (`OLE IDropTarget`).
- **In-Place Details Drawer / Side Panel:** Click any installed app to view permissions, ABIs, engines, SDK levels, heap cap, data size, and compatibility warnings without opening CLI.
- **Confirmation Toast / Modal on Remove:** Prevent accidental uninstalls with a sleek dark confirm dialog showing sandbox size being removed.
- **Keyboard Shortcuts:** `Enter` to launch, `Delete` to remove, `Ctrl+O` to install APK, `F5` to refresh, `Ctrl+F` to search.
- **Optional `.apk` File Association Toggle:** Reversible per-user `HKCU` registration (`apvm.exe inspect/install`) with an off switch.
- **Tray Minimize & Running Apps Monitor:** Optional panel listing active APVM child processes with live Working Set MB and one-click Kill.
- **Custom Window Icon:** Embed APVM's own multi-size `.ico` via a tiny `build.rs` Win32 resource script so Taskbar/Explorer show a crisp branded icon.

## 2. Game & Non-XML Engine Runners
- **Ren'Py Native Bridge (Direct PC Launch for `LustfulStudent` & Visual Novels):**
  - Auto-detect `assets/x-game/` (`x-` prefix stripping already built via `apvm extract-renpy`).
  - Support optional user-supplied portable **Ren'Py 7 / 8 Windows SDK** (`engines\renpy\renpy.exe`) so Ren'Py APKs launch in 1 click at ~100–250 MB RAM with zero WSL and zero Android VM!
  - Auto-detect Python 2.7 (`bytecode-27.rpyb` → Ren'Py 7) vs Python 3 (`bytecode-3*.rpyb` → Ren'Py 8) from the APK.
- **In-Process WebView2 COM Host (`ICoreWebView2Controller`):**
  - Replace external `msedge.exe --app` launch with true embedded WebView2 inside APVM's own dark Win32 frame.
  - Inject real `window.<BridgeName>` shim (`addJavascriptInterface`) + `localStorage` persistence + custom `apvm://` virtual host for CORS-free local assets.
- **RPG Maker / HTML5 / Construct / Twine / Godot Web Runners:** Auto-detect `www/index.html` or `.pck` assets.
- **Tier 2 WHPX/QEMU Seamless App Mode:**
  - Guided setup wizard showing exact one-line WHPX enable command and download checklist (never auto-downloads without opt-in).
  - Auto-install APK over forwarded `127.0.0.1:5555` ADB and launch its `Activity` automatically.
  - Shared folder (`virtio-9p` / ADB sync) for saves and screenshots.
  - Idle auto-suspend / snapshot save-state for faster warm boots (~3–5 s vs 20 s cold).
- **Honest ARM-Only Engine Guardrails:**
  - Detect IL2CPP vs Mono Unity, Unreal, and native ARM-only libraries early and show a one-click copyable compatibility summary.

## 3. Tier 1 Dalvik VM (`apvm-vm`)
- **Exception Handling (`try`/`catch`/`finally`):** Parse `try_item` + `encoded_catch_handler_list` in `code_item` and unwind across frames cleanly.
- **Missing Core Opcodes:** `filled-new-array`, `fill-array-data`, `packed-switch`, `sparse-switch`, float/double binary ops (`0xa6..=0xaf`, `0xc6..=0xcf`), `cmpl`/`cmpg` edge cases, `monitor-enter`/`exit`.
- **Static Class Initializers (`<clinit>`):** Automatically invoke `<clinit>()V` once per class before first field access or instantiation.
- **Mark-and-Sweep / Refcount GC:** Reclaim unreachable heap objects instead of bump-allocating until `heap_limit_bytes`.
- **Thread / Coroutine Support (Cooperative or OS Threads):** Minimal `java.lang.Thread`, `Runnable`, `Handler`, `Looper`, `ExecutorService`, and Kotlin `Continuation` shims (needed for real Kotlin apps like `SuperFreezZ`!).
- **Interface & Annotation Dispatch:** Proper `itable` resolution and `const-class` / `Class.getName()` reflection stubs.
- **Instruction Cache / Pre-Decoded IR:** Decode DEX opcodes once per method into a compact enum slice for ~5–10× faster execution.
- **Configurable Execution Watchdog:** Per-app step/time budget with cancel button for stuck loops.

## 4. Android Framework & UI Shims (`apvm-fw` & `apvm-ui`)
- **Real `View` Data Binding:** Wire `setContentView(resId)` → `findViewById(resId)` → `TextView.setText`, `Button.setOnClickListener`, `EditText.getText`, `CheckBox.isChecked` directly between `apvm-vm` and Win32 HWNDs!
- **Direct2D / DirectWrite Renderer:** Optional hardware-accelerated canvas (smooth rounded corners, alpha blending, custom Android `Canvas`/`Paint`, vector drawables, SVG/adaptive icons).
- **Rich Layout Resolution:** Resolve `@style/`, `?attr/actionBarSize`, `dp`/`sp` DPI math, `paddingLeft/Right/Top/Bottom`, `layout_margin*`, `layout_weight`, `gravity`, `layout_below`/`layout_alignParent*` (true `RelativeLayout` pass), and `ConstraintLayout` constraints.
- **Additional Java/Kotlin Shims:** `java.lang.Thread.getStackTrace`, `String.format`, `Arrays`, `Collections`, `LinkedHashMap`, `HashSet`, `Pattern`/`Matcher`, `URI`/`URL`, `ByteArrayOutputStream`, `BufferedReader`, `kotlin.jvm.internal.Intrinsics`.
- **Networking Shim (`WinHTTP`):** `HttpURLConnection` / basic `OkHttp` bridge gated strictly by `allow_internet` + manifest `INTERNET` permission.
- **Resources API:** Full `Resources.getString()`, `getColor()`, `getDimension()`, `getDrawable()`, `AssetManager.open()`, and locale/string-array support.
- **Notifications & Toasts:** Real non-blocking floating toast banner / Windows toast notification.
- **WebP / Adaptive Icon Decoding:** Decode `icon.webp` (used by modern APKs like Fossify Gallery) and adaptive `<adaptive-icon>` XML layers (`background` + `foreground`) into crisp `icon.ico`.
- **Multi-Activity Navigation Stack:** Real `startActivity(Intent)` pushing onto a back stack so `← Back` / `Esc` pops back to the previous `Activity` with `onPause`/`onResume`.
- **Dark-Mode Win32 Controls:** Custom owner-drawn `EditText`, `CheckBox`, `ProgressBar`, and dark scrollbar (`SetWindowTheme("DarkMode_Explorer")`) so zero bright-white controls remain in dark mode.

## 5. Code Quality, Audit & Architecture
- **Shared Core Crate (`apvm-core`):** Move `ApkBundle`, `fmt_bytes`, and app launch orchestration out of `apvm-app/src/main.rs` into a testable library crate.
- **Explicit Error Enum (`thiserror`-style or clean typed enums):** Replace string errors with structured error types across `apvm-apk`, `apvm-sandbox`, `apvm-ui`, and `apvm-vmhost`.
- **Safe `Win32` RAII Wrappers:** Wrap `Hfont`, `Hbrush`, `Hpen`, and `Hdrop` in `Drop` guards so early returns can never leak GDI handles.
- **Structured Logging (`data/logs/apvm.log`):** Ring-buffered rotating log file (no console spam) viewable via an in-GUI "View Log" button.
- **Fuzz & Property Tests:** Fuzz `parse_axml`, `parse_arsc`, `DexFile::parse`, and `png_to_ico` against truncated/corrupt inputs.
- **Split Large Files:** Keep every module focused and under ~400 lines as shims expand.

## 6. Security, Privacy & Sandboxing
- **APK Signature Verification (v1/v2/v3):** Verify ZIP signatures and display signer SHA-256 fingerprint before install.
- **Strict Permission Controls:** Per-app toggles for `INTERNET`, `FILES`, `CAMERA`, `MIC`, and clipboard access in `meta.json`.
- **Job Object Memory Hard Limit:** Wrap child `apvm.exe run` processes in a Windows **Job Object** (`JOB_OBJECT_LIMIT_PROCESS_MEMORY`) so a misbehaving app can *never* exhaust a 4 GB laptop.
- **Read-Only APK Mount & Backup Export/Import:** One-click zip backup/restore of `data/apps/<pkg>/` (saves + prefs + SQLite DBs).

## 7. Performance & Packaging
- **Zero-Copy Memory-Mapped DEX / APK Loading:** Faster cold start on large 50–150 MB game APKs (lower RSS spikes).
- **Caching Parsed Manifests & Icons:** Store pre-computed `inspect.json` so opening the Library with 50+ apps stays `< 30 ms`.
- **GitHub Actions CI & Checksums:** Automated `cargo test`, `clippy`, `release` build, SHA-256 manifest, and zipped portable artifact.
- **Portable Update Checker (Opt-in):** Manual "Check for Updates" button (zero background network calls).
