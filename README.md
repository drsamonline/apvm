# APVM — Portable Zero-WSL Android APK & Game Runner for Windows

<!-- visual:start -->
<p align="center">
  <img src="assets/readme/card.svg" alt="apvm: Portable zero-WSL Android APK and game runner for Windows, pure Rust + Win32" width="100%">
</p>
<!-- visual:end -->

**Tests:** 22 passed — `cargo test`, run in CI.


**Page:** https://drsamonline.github.io/apvm/


[![licence](https://img.shields.io/badge/licence-MIT-blue)](LICENSE) [![language](https://img.shields.io/badge/language-rust-orange)](#build) [![platform](https://img.shields.io/badge/platform-windows%2010%20%2F%2011-lightgrey)](#build)

**APVM** is an ultra-lightweight, 100% portable Windows x64 Android package runner and compatibility analyzer built in pure Rust + Win32 (`~0.8 MB` binary, `~10 MB` idle RAM, zero WSL, zero Electron).

## Highlights

- **Zero WSL & Portable:** Everything (`data/`, `engines/`, `vm/`) lives alongside `apvm.exe`.
- **Multi-Format Support:** Installs and inspects `.apk`, `.xapk`, `.apks`, and `.apkm` split/OBB bundles.
- **Non-Blocking UI & Live Progress:** Large APK/XAPK installs, asset extractions, and dependency downloads run on background worker threads with a live progress bar and a togglable **Verbose** log panel.
- **Easy Mode & Advanced Mode:** Novice-friendly 1-row launcher with plain-English labels, plus a full 2-row power-user mode (shortcuts, sandbox explorer, network toggle, ZIP backups, WHPX/VM tools, log viewer).
- **Customisation & Themes:** System Auto, Dark Slate, Light, Midnight Blue, and High Contrast themes; configurable Dalvik heap cap, default network policy, dependency download policy, and per-user `.apk`/`.xapk` file associations.
- **Smart Uninstall:** Removing an app asks whether to **keep settings, save files & modified folders** (automatically restored on reinstall) or delete everything permanently.
- **First-Run Dependency Setup:** Prompts on first launch to either download all portable game runners upfront or download them on-demand when an app needs one.
- **Broad Engine & Runtime Support:**
  - **Tier A (Native Direct):** Pure-Rust Dalvik VM (`apvm-vm`), Win32 layout renderer, `winsqlite3` SQLite, JSON `SharedPreferences`.
  - **Tier B (Hybrid WebView2):** Edge `--app` host for HTML5 / Cordova / Capacitor / RPG Maker MV & MZ / Construct / Phaser / PixiJS / GDevelop / Three.js / PlayCanvas / TyranoScript.
  - **PC Game Bridges (Zero VM):** Native Windows runners for **Ren'Py 7 & 8**, **Godot 3 & 4**, and **LÖVE2D**.
  - **Tier C / D & Optional Tier 2:** Honest detection for Unity (Mono / IL2CPP), Unreal, Flutter, React Native, Adobe AIR, Solar2D, SDL2, Clickteam Fusion, MonoGame, EasyRPG, plus optional WHPX + portable QEMU + Android-x86 Lite.

## Build & Test

```powershell
cargo check --workspace
cargo test --workspace
cargo build --release
```

## License

MIT — see [LICENSE](LICENSE).

---

## Support

**Sponsor:** [GitHub Sponsors](https://github.com/sponsors/drsamonline) · [Ko-fi](https://ko-fi.com/matneo) · [PayPal](https://paypal.me/drsohilmomin?locale.x=en_GB&country.x=IN) · [books](https://www.amazon.com/stores/author/B08ZT331LY/allbooks) · UPI `drsohilboi@ybl` — free, offline, no account

Nothing is gated behind it: no accounts, no tracking.
