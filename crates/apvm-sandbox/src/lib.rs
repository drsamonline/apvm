//! Portable per-app sandbox manager, PNG->ICO converter, and Windows Desktop shortcut creator.

use apvm_apk::{inspect_apk, ApkReport};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub first_run_done: bool,
    #[serde(default = "default_true")]
    pub easy_mode: bool,
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_policy")]
    pub download_policy: String,
    #[serde(default = "default_heap")]
    pub default_heap_mb: usize,
    #[serde(default = "default_true")]
    pub default_allow_internet: bool,
    #[serde(default)]
    pub verbose_mode: bool,
}

fn default_true() -> bool {
    true
}
fn default_theme() -> String {
    "system".to_string()
}
fn default_policy() -> String {
    "on_demand".to_string()
}
fn default_heap() -> usize {
    64
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            first_run_done: false,
            easy_mode: true,
            theme: default_theme(),
            download_policy: default_policy(),
            default_heap_mb: default_heap(),
            default_allow_internet: true,
            verbose_mode: false,
        }
    }
}

pub fn load_config(data_root: &Path) -> AppConfig {
    let p = data_root.join("config.json");
    if let Ok(txt) = fs::read_to_string(&p) {
        if let Ok(cfg) = serde_json::from_str::<AppConfig>(&txt) {
            return cfg;
        }
    }
    AppConfig::default()
}

pub fn save_config(data_root: &Path, cfg: &AppConfig) -> Result<(), String> {
    fs::create_dir_all(data_root).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    fs::write(data_root.join("config.json"), json).map_err(|e| e.to_string())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledApp {
    pub package: String,
    pub label: String,
    pub version_name: String,
    pub version_code: u32,
    pub tier: String,
    pub estimated_ram_mb: String,
    pub allow_internet: bool,
    pub heap_mb: usize,
    pub apk_size_bytes: u64,
    pub has_icon: bool,
    pub installed_epoch_s: u64,
    #[serde(default)]
    pub primary_engine: String,
    #[serde(default = "default_true")]
    pub allow_files: bool,
    #[serde(default)]
    pub allow_camera: bool,
    #[serde(default)]
    pub allow_mic: bool,
    #[serde(default = "default_true")]
    pub allow_clipboard: bool,
}

/// Validates an Android package name so it can never escape `data/apps/`.
pub fn is_safe_package_name(pkg: &str) -> bool {
    !pkg.is_empty()
        && pkg.len() <= 160
        && !pkg.contains("..")
        && pkg
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// Returns the portable `data/` root adjacent to `apvm.exe` (falls back to current dir).
pub fn portable_data_root() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
        .join("data")
}

pub fn app_dir(data_root: &Path, pkg: &str) -> Result<PathBuf, String> {
    if !is_safe_package_name(pkg) {
        return Err(format!("invalid package name: '{pkg}'"));
    }
    Ok(data_root.join("apps").join(pkg))
}

/// Wraps raw PNG bytes inside a valid Windows `.ico` container (Vista+ PNG-in-ICO format).
/// Extracts width/height directly from the PNG IHDR chunk with zero extra crates.
pub fn png_to_ico(png_bytes: &[u8]) -> Result<Vec<u8>, String> {
    if png_bytes.len() < 24 || &png_bytes[0..8] != b"\x89PNG\r\n\x1a\n" {
        return Err("input is not a valid PNG".to_string());
    }
    let w = u32::from_be_bytes([png_bytes[16], png_bytes[17], png_bytes[18], png_bytes[19]]);
    let h = u32::from_be_bytes([png_bytes[20], png_bytes[21], png_bytes[22], png_bytes[23]]);
    // In ICO directory entries, 0 encodes 256 (or larger PNGs handled gracefully by Explorer)
    let ico_w = if w >= 256 { 0u8 } else { w as u8 };
    let ico_h = if h >= 256 { 0u8 } else { h as u8 };

    let mut out = Vec::with_capacity(22 + png_bytes.len());
    // ICONDIR (6 bytes)
    out.extend_from_slice(&0u16.to_le_bytes()); // reserved
    out.extend_from_slice(&1u16.to_le_bytes()); // type: 1 = ICO
    out.extend_from_slice(&1u16.to_le_bytes()); // count: 1 image
    // ICONDIRENTRY (16 bytes)
    out.push(ico_w);
    out.push(ico_h);
    out.push(0); // color count
    out.push(0); // reserved
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&32u16.to_le_bytes()); // bit count
    out.extend_from_slice(&(png_bytes.len() as u32).to_le_bytes()); // bytes in res
    out.extend_from_slice(&22u32.to_le_bytes()); // image offset
    out.extend_from_slice(png_bytes);
    Ok(out)
}

/// Buffered file copy with progress callback (64 KB chunks) so large APKs never stall silently.
fn copy_file_with_progress(
    src: &Path,
    dst: &Path,
    mut on_progress: impl FnMut(u64, u64),
) -> Result<u64, String> {
    let total = fs::metadata(src).map(|m| m.len()).unwrap_or(0);
    let mut r = File::open(src).map_err(|e| format!("failed to open '{}': {e}", src.display()))?;
    let mut w = File::create(dst).map_err(|e| format!("failed to create '{}': {e}", dst.display()))?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut copied = 0u64;
    loop {
        let n = r.read(&mut buf).map_err(|e| format!("read error: {e}"))?;
        if n == 0 {
            break;
        }
        w.write_all(&buf[..n]).map_err(|e| format!("write error: {e}"))?;
        copied += n as u64;
        on_progress(copied, total);
    }
    Ok(copied)
}

/// Installs an `.apk`, `.xapk`, `.apks`, or `.apkm` into `data_root/apps/<pkg>/`,
/// streams progress, extracts icon PNG + ICO, and caches `inspect.json`.
pub fn install_package_with_progress(
    data_root: &Path,
    pkg_path: &Path,
    mut on_progress: impl FnMut(u32, &str),
) -> Result<InstalledApp, String> {
    on_progress(5, &format!("Inspecting {}...", pkg_path.file_name().and_then(|s| s.to_str()).unwrap_or("package")));
    let report = inspect_apk(pkg_path).map_err(|e| format!("failed to inspect package: {e}"))?;
    let pkg = report.manifest.package.clone();
    let dir = app_dir(data_root, &pkg)?;
    let cfg = load_config(data_root);

    for sub in ["files", "cache", "shared_prefs", "databases"] {
        fs::create_dir_all(dir.join(sub)).map_err(|e| e.to_string())?;
    }

    // Restore previously preserved settings/saves if user uninstalled with "Keep Saves"
    let saved_dir = data_root.join("saved_data").join(&pkg);
    if saved_dir.is_dir() {
        let _ = copy_dir_recursive(&saved_dir, &dir);
        let _ = fs::remove_dir_all(&saved_dir);
    }

    let dest_apk = dir.join("app.apk");
    let mut has_icon = false;

    let is_split_bundle = report.bundle_format != "APK" && !report.bundle_format.is_empty();
    if is_split_bundle {
        on_progress(15, &format!("Extracting {} bundle...", report.bundle_format));
        let f = File::open(pkg_path).map_err(|e| format!("open bundle failed: {e}"))?;
        let mut z = ZipArchive::new(f).map_err(|e| format!("zip bundle failed: {e}"))?;
        let total = z.len().max(1);
        let mut best_base: Option<String> = None;
        let mut best_size = 0u64;
        for i in 0..total {
            if let Ok(e) = z.by_index_raw(i) {
                let n = e.name().to_string();
                let lower = n.to_ascii_lowercase();
                if lower.ends_with(".apk") {
                    let fname = lower.rsplit('/').next().unwrap_or(&lower);
                    if fname == "base.apk" || fname == "base-master.apk" {
                        best_base = Some(n);
                        break;
                    } else if !fname.starts_with("config.") && !fname.starts_with("split_config.") && e.size() > best_size {
                        best_size = e.size();
                        best_base = Some(n);
                    } else if best_base.is_none() {
                        best_base = Some(n);
                    }
                }
            }
        }
        let base_name = best_base.ok_or_else(|| "No base APK found inside bundle".to_string())?;
        for i in 0..total {
            let pct = 15 + ((i * 60) / total) as u32;
            let Ok(mut entry) = z.by_index(i) else { continue };
            if entry.is_dir() {
                continue;
            }
            let name = entry.name().to_string();
            let lower = name.to_ascii_lowercase();
            if name == base_name {
                on_progress(pct, &format!("Extracting base APK ({name})..."));
                let mut out = File::create(&dest_apk).map_err(|e| e.to_string())?;
                std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
            } else if lower.ends_with(".apk") {
                let fname = name.rsplit('/').next().unwrap_or(&name);
                let splits_dir = dir.join("splits");
                let _ = fs::create_dir_all(&splits_dir);
                if let Ok(mut out) = File::create(splits_dir.join(fname)) {
                    let _ = std::io::copy(&mut entry, &mut out);
                }
            } else if lower.ends_with(".obb") {
                on_progress(pct, &format!("Extracting OBB ({name})..."));
                let fname = name.rsplit('/').next().unwrap_or(&name);
                let obb_dir = dir.join("obb");
                let _ = fs::create_dir_all(&obb_dir);
                if let Ok(mut out) = File::create(obb_dir.join(fname)) {
                    let _ = std::io::copy(&mut entry, &mut out);
                }
            } else if lower == "icon.png" {
                let mut buf = Vec::new();
                if entry.read_to_end(&mut buf).is_ok() && !buf.is_empty() {
                    let _ = fs::write(dir.join("icon.png"), &buf);
                    if let Ok(ico) = png_to_ico(&buf) {
                        if fs::write(dir.join("icon.ico"), ico).is_ok() {
                            has_icon = true;
                        }
                    }
                }
            }
        }
    } else {
        copy_file_with_progress(pkg_path, &dest_apk, |done, total| {
            let pct = (done * 65)
                .checked_div(total)
                .map(|p| 10 + p as u32)
                .unwrap_or(40);
            on_progress(
                pct.min(75),
                &format!(
                    "Copying APK... {:.1} / {:.1} MB",
                    done as f64 / (1024.0 * 1024.0),
                    total as f64 / (1024.0 * 1024.0)
                ),
            );
        })?;
    }

    on_progress(82, "Extracting app icon & caching metadata...");
    if !has_icon {
        if let Some(ref ic_path) = report.manifest.app_icon_path {
            if let Ok(f) = File::open(&dest_apk) {
                if let Ok(mut z) = ZipArchive::new(f) {
                    let mut buf = Vec::new();
                    if let Ok(mut e) = z.by_name(ic_path) {
                        if e.read_to_end(&mut buf).is_ok() && !buf.is_empty() {
                            if ic_path.to_ascii_lowercase().ends_with(".png") {
                                let _ = fs::write(dir.join("icon.png"), &buf);
                                if let Ok(ico) = png_to_ico(&buf) {
                                    if fs::write(dir.join("icon.ico"), ico).is_ok() {
                                        has_icon = true;
                                    }
                                }
                            } else {
                                let _ = fs::write(dir.join("icon.webp"), &buf);
                            }
                        }
                    }
                }
            }
        }
    }

    let _ = save_cached_report(&dir, &report);

    let epoch = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let tier_short = match report.tier {
        apvm_apk::CompatTier::A => "A",
        apvm_apk::CompatTier::B => "B",
        apvm_apk::CompatTier::C => "C",
        apvm_apk::CompatTier::D => "D",
    }
    .to_string();

    let primary_engine = if report.detected_engines.iter().any(|e| e == "Ren'Py") {
        match &report.renpy_version {
            Some(v) => format!("Ren'Py {v}"),
            None => "Ren'Py".to_string(),
        }
    } else if report.detected_engines.iter().any(|e| e == "Godot") {
        match report.godot_major {
            Some(m) => format!("Godot {m}"),
            None => "Godot".to_string(),
        }
    } else if report.detected_engines.iter().any(|e| e == "Unity") {
        match &report.unity_backend {
            Some(b) => format!("Unity ({b})"),
            None => "Unity".to_string(),
        }
    } else if let Some(first) = report.detected_engines.first() {
        first.clone()
    } else {
        "Android".to_string()
    };

    let meta = InstalledApp {
        package: pkg,
        label: report
            .manifest
            .app_label
            .unwrap_or_else(|| report.manifest.package.clone()),
        version_name: report
            .manifest
            .version_name
            .unwrap_or_else(|| "-".to_string()),
        version_code: report.manifest.version_code.unwrap_or(0),
        tier: tier_short,
        estimated_ram_mb: report.estimated_ram_mb,
        allow_internet: cfg.default_allow_internet,
        heap_mb: cfg.default_heap_mb,
        apk_size_bytes: report.file_size_bytes,
        has_icon,
        installed_epoch_s: epoch,
        primary_engine,
        allow_files: true,
        allow_camera: false,
        allow_mic: false,
        allow_clipboard: true,
    };

    save_meta(&dir, &meta)?;
    on_progress(100, &format!("Installed {}", meta.label));
    Ok(meta)
}

/// Installs an `.apk`/`.xapk`/`.apks`/`.apkm` into `data_root/apps/<pkg>/`.
pub fn install_apk(data_root: &Path, apk_path: &Path) -> Result<InstalledApp, String> {
    install_package_with_progress(data_root, apk_path, |_, _| {})
}

pub fn save_cached_report(dir: &Path, report: &ApkReport) -> Result<(), String> {
    let json = serde_json::to_string_pretty(report).map_err(|e| e.to_string())?;
    fs::write(dir.join("inspect.json"), json).map_err(|e| e.to_string())
}

pub fn load_cached_report(data_root: &Path, pkg: &str) -> Option<ApkReport> {
    let dir = app_dir(data_root, pkg).ok()?;
    let txt = fs::read_to_string(dir.join("inspect.json")).ok()?;
    serde_json::from_str::<ApkReport>(&txt).ok()
}

fn save_meta(dir: &Path, meta: &InstalledApp) -> Result<(), String> {
    let json = serde_json::to_string_pretty(meta).map_err(|e| e.to_string())?;
    fs::write(dir.join("meta.json"), json).map_err(|e| e.to_string())
}

pub fn load_meta(data_root: &Path, pkg: &str) -> Result<InstalledApp, String> {
    let dir = app_dir(data_root, pkg)?;
    let text = fs::read_to_string(dir.join("meta.json"))
        .map_err(|_| format!("app '{pkg}' is not installed"))?;
    serde_json::from_str(&text).map_err(|e| format!("corrupt metadata for '{pkg}': {e}"))
}

pub fn list_apps(data_root: &Path) -> Vec<InstalledApp> {
    let apps_dir = data_root.join("apps");
    let Ok(rd) = fs::read_dir(apps_dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let meta_path = entry.path().join("meta.json");
        if let Ok(text) = fs::read_to_string(meta_path) {
            if let Ok(meta) = serde_json::from_str::<InstalledApp>(&text) {
                out.push(meta);
            }
        }
    }
    out.sort_by_key(|a| a.label.to_lowercase());
    out
}

pub fn set_allow_internet(data_root: &Path, pkg: &str, allow: bool) -> Result<InstalledApp, String> {
    let dir = app_dir(data_root, pkg)?;
    let mut meta = load_meta(data_root, pkg)?;
    meta.allow_internet = allow;
    save_meta(&dir, &meta)?;
    Ok(meta)
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    if !src.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(dst).map_err(|e| e.to_string())?;
    let rd = fs::read_dir(src).map_err(|e| e.to_string())?;
    for entry in rd.flatten() {
        let sp = entry.path();
        let dp = dst.join(entry.file_name());
        if sp.is_dir() {
            copy_dir_recursive(&sp, &dp)?;
        } else if sp.is_file() {
            fs::copy(&sp, &dp).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

pub fn remove_app(data_root: &Path, pkg: &str) -> Result<(), String> {
    let dir = app_dir(data_root, pkg)?;
    if !dir.exists() {
        return Err(format!("app '{pkg}' is not installed"));
    }
    fs::remove_dir_all(&dir).map_err(|e| format!("failed to remove '{pkg}': {e}"))
}

/// Removes the installed app while preserving user settings, save files, databases,
/// OBBs, and modified directories under `data/saved_data/<pkg>/` for future reinstalls.
pub fn remove_app_keep_saves(data_root: &Path, pkg: &str) -> Result<PathBuf, String> {
    let dir = app_dir(data_root, pkg)?;
    if !dir.exists() {
        return Err(format!("app '{pkg}' is not installed"));
    }
    let save_root = data_root.join("saved_data").join(pkg);
    fs::create_dir_all(&save_root).map_err(|e| e.to_string())?;

    for sub in ["files", "shared_prefs", "databases", "obb"] {
        let src = dir.join(sub);
        if src.is_dir() {
            let _ = copy_dir_recursive(&src, &save_root.join(sub));
        }
    }
    let renpy_saves = dir.join("renpy_project").join("game").join("saves");
    if renpy_saves.is_dir() {
        let _ = copy_dir_recursive(&renpy_saves, &save_root.join("renpy_project").join("game").join("saves"));
    }
    // Also preserve any extra user-created top-level directories inside the sandbox
    let known_base = [
        "files",
        "cache",
        "shared_prefs",
        "databases",
        "obb",
        "splits",
        "renpy_project",
        "godot_pack",
        "godot_project",
        "love_game",
        "web_app",
    ];
    if let Ok(rd) = fs::read_dir(&dir) {
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                if let Some(name) = entry.file_name().to_str() {
                    if !known_base.contains(&name) {
                        let _ = copy_dir_recursive(&p, &save_root.join(name));
                    }
                }
            }
        }
    }

    fs::remove_dir_all(&dir).map_err(|e| format!("failed to remove '{pkg}': {e}"))?;
    Ok(save_root)
}

/// Computes total disk usage (in bytes) of an installed app's sandbox folder.
pub fn dir_size_bytes(path: &Path) -> u64 {
    let mut total = 0u64;
    let Ok(rd) = fs::read_dir(path) else {
        return 0;
    };
    for e in rd.flatten() {
        let p = e.path();
        if let Ok(md) = e.metadata() {
            if md.is_file() {
                total += md.len();
            } else if md.is_dir() {
                total += dir_size_bytes(&p);
            }
        }
    }
    total
}

/// Appends a timestamped line to `data/logs/apvm.log`, rotating at 512 KB.
pub fn append_log(data_root: &Path, line: &str) {
    let log_dir = data_root.join("logs");
    let _ = fs::create_dir_all(&log_dir);
    let log_path = log_dir.join("apvm.log");
    if let Ok(md) = fs::metadata(&log_path) {
        if md.len() > 512 * 1024 {
            let bak = log_dir.join("apvm.log.1");
            let _ = fs::rename(&log_path, bak);
        }
    }
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(&log_path) {
        let _ = writeln!(f, "[{ts}] {line}");
    }
}

/// Reads the last `max_lines` from `data/logs/apvm.log`.
pub fn read_log_tail(data_root: &Path, max_lines: usize) -> String {
    let log_path = data_root.join("logs").join("apvm.log");
    let Ok(txt) = fs::read_to_string(&log_path) else {
        return "No log entries yet.".to_string();
    };
    let lines: Vec<&str> = txt.lines().collect();
    let start = lines.len().saturating_sub(max_lines);
    lines[start..].join("\r\n")
}

/// Exports an app's sandbox data (`files/`, `shared_prefs/`, `databases/`, `meta.json`) to a portable `.zip` backup.
pub fn export_app_backup(data_root: &Path, pkg: &str, dest_zip: &Path) -> Result<u64, String> {
    let dir = app_dir(data_root, pkg)?;
    if !dir.exists() {
        return Err(format!("app '{pkg}' is not installed"));
    }
    let out_file = File::create(dest_zip).map_err(|e| format!("create backup failed: {e}"))?;
    let mut zw = ZipWriter::new(out_file);
    let opts = SimpleFileOptions::default();
    let mut count = 0u64;

    fn add_dir(
        zw: &mut ZipWriter<File>,
        base: &Path,
        cur: &Path,
        opts: SimpleFileOptions,
        count: &mut u64,
    ) -> Result<(), String> {
        let Ok(rd) = fs::read_dir(cur) else { return Ok(()) };
        for entry in rd.flatten() {
            let p = entry.path();
            let rel = p
                .strip_prefix(base)
                .map(|r| r.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            if rel == "app.apk" || rel.starts_with("renpy_project/") || rel.starts_with("godot_pack/") {
                continue;
            }
            if p.is_dir() {
                add_dir(zw, base, &p, opts, count)?;
            } else if p.is_file() {
                zw.start_file(&rel, opts).map_err(|e| e.to_string())?;
                let mut f = File::open(&p).map_err(|e| e.to_string())?;
                std::io::copy(&mut f, zw).map_err(|e| e.to_string())?;
                *count += 1;
            }
        }
        Ok(())
    }

    add_dir(&mut zw, &dir, &dir, opts, &mut count)?;
    zw.finish().map_err(|e| e.to_string())?;
    Ok(count)
}

/// Restores an app's sandbox data from a `.zip` backup into `data_root/apps/<pkg>/` (with zip-slip guard).
pub fn import_app_backup(data_root: &Path, pkg: &str, src_zip: &Path) -> Result<u64, String> {
    let dir = app_dir(data_root, pkg)?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let f = File::open(src_zip).map_err(|e| format!("open backup failed: {e}"))?;
    let mut z = ZipArchive::new(f).map_err(|e| format!("invalid backup zip: {e}"))?;
    let mut count = 0u64;
    for i in 0..z.len() {
        let Ok(mut entry) = z.by_index(i) else { continue };
        if entry.is_dir() {
            continue;
        }
        let rel = entry.name().replace('\\', "/");
        let clean: Vec<&str> = rel
            .split('/')
            .filter(|s| !s.is_empty() && *s != "." && *s != "..")
            .collect();
        if clean.is_empty() {
            continue;
        }
        let out_path = dir.join(clean.join("/"));
        if let Some(p) = out_path.parent() {
            let _ = fs::create_dir_all(p);
        }
        let mut out = File::create(&out_path).map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
        count += 1;
    }
    Ok(count)
}

/// Registers or unregisters `.apk` & `.xapk` per-user file association in `HKCU\Software\Classes` (no Admin needed).
pub fn set_apk_file_association(enable: bool, exe_path: &Path) -> Result<String, String> {
    let exe_esc = exe_path.display().to_string().replace('\'', "''");
    let script = if enable {
        format!(
            "New-Item -Path 'HKCU:\\Software\\Classes\\.apk' -Force | Out-Null; \
             Set-ItemProperty -Path 'HKCU:\\Software\\Classes\\.apk' -Name '(default)' -Value 'APVM.Package'; \
             New-Item -Path 'HKCU:\\Software\\Classes\\.xapk' -Force | Out-Null; \
             Set-ItemProperty -Path 'HKCU:\\Software\\Classes\\.xapk' -Name '(default)' -Value 'APVM.Package'; \
             New-Item -Path 'HKCU:\\Software\\Classes\\APVM.Package\\shell\\open\\command' -Force | Out-Null; \
             Set-ItemProperty -Path 'HKCU:\\Software\\Classes\\APVM.Package\\shell\\open\\command' -Name '(default)' -Value '\"{exe_esc}\" install \"%1\"'"
        )
    } else {
        "Remove-Item -Path 'HKCU:\\Software\\Classes\\.apk' -Recurse -ErrorAction SilentlyContinue; \
         Remove-Item -Path 'HKCU:\\Software\\Classes\\.xapk' -Recurse -ErrorAction SilentlyContinue; \
         Remove-Item -Path 'HKCU:\\Software\\Classes\\APVM.Package' -Recurse -ErrorAction SilentlyContinue"
            .to_string()
    };
    let out = Command::new("powershell")
        .args(["-NoProfile", "-Command", &script])
        .output()
        .map_err(|e| format!("PowerShell error: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(if enable {
        "Registered .apk and .xapk file associations for current user.".to_string()
    } else {
        "Removed .apk and .xapk file associations.".to_string()
    })
}

/// Resolves an installed package's `app.apk` path if installed.
pub fn installed_apk_path(data_root: &Path, pkg: &str) -> Option<PathBuf> {
    let dir = app_dir(data_root, pkg).ok()?;
    let apk = dir.join("app.apk");
    if apk.exists() {
        Some(apk)
    } else {
        None
    }
}

/// Creates a Windows Desktop `.lnk` shortcut pointing to `apvm.exe run <pkg>`.
pub fn create_desktop_shortcut(
    data_root: &Path,
    pkg: &str,
    exe_path: &Path,
) -> Result<PathBuf, String> {
    let meta = load_meta(data_root, pkg)?;
    let dir = app_dir(data_root, pkg)?;
    let ico_path = dir.join("icon.ico");
    let safe_label: String = meta
        .label
        .chars()
        .filter(|c| !matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        .collect();
    let lnk_name = if safe_label.trim().is_empty() {
        pkg.to_string()
    } else {
        safe_label.trim().to_string()
    };

    let ps_esc = |s: &str| s.replace('\'', "''");
    let icon_line = if ico_path.exists() {
        format!("$s.IconLocation = '{}';", ps_esc(&ico_path.display().to_string()))
    } else {
        String::new()
    };
    let work_dir = exe_path
        .parent()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| ".".to_string());

    let script = format!(
        "$ws = New-Object -ComObject WScript.Shell; \
         $desk = [Environment]::GetFolderPath('Desktop'); \
         $lnk = Join-Path $desk '{name}.lnk'; \
         $s = $ws.CreateShortcut($lnk); \
         $s.TargetPath = '{exe}'; \
         $s.Arguments = 'run {pkg}'; \
         $s.WorkingDirectory = '{wd}'; \
         {ico} \
         $s.Save(); \
         Write-Output $lnk",
        name = ps_esc(&lnk_name),
        exe = ps_esc(&exe_path.display().to_string()),
        pkg = ps_esc(pkg),
        wd = ps_esc(&work_dir),
        ico = icon_line,
    );

    let out = Command::new("powershell")
        .args(["-NoProfile", "-Command", &script])
        .output()
        .map_err(|e| format!("failed to run PowerShell for shortcut: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    let lnk_out = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Ok(PathBuf::from(lnk_out))
}

pub fn open_data_folder(data_root: &Path, pkg: &str) -> Result<(), String> {
    let dir = app_dir(data_root, pkg)?;
    if !dir.exists() {
        return Err(format!("sandbox folder for '{pkg}' does not exist"));
    }
    Command::new("explorer")
        .arg(&dir)
        .spawn()
        .map_err(|e| format!("failed to open Explorer: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_path_traversal_package_names() {
        let root = std::env::temp_dir().join("apvm_sb_test_trav");
        assert!(app_dir(&root, "../windows").is_err());
        assert!(app_dir(&root, "a\\b").is_err());
        assert!(app_dir(&root, "").is_err());
        assert!(app_dir(&root, "com.example.good_app").is_ok());
    }

    #[test]
    fn wraps_png_into_valid_ico_header() {
        // Minimal 16x16 PNG magic + IHDR stub (24 bytes)
        let mut png = Vec::from(&b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR"[..]);
        png.extend_from_slice(&16u32.to_be_bytes());
        png.extend_from_slice(&16u32.to_be_bytes());
        png.extend_from_slice(&[8, 6, 0, 0]);
        let ico = png_to_ico(&png).unwrap();
        assert_eq!(ico.len(), 22 + png.len());
        assert_eq!(&ico[0..4], &[0, 0, 1, 0]); // ICO header
        assert_eq!(ico[6], 16); // width
        assert_eq!(ico[7], 16); // height
        assert_eq!(&ico[22..30], b"\x89PNG\r\n\x1a\n");
    }

    #[test]
    fn install_toggle_list_remove_real_apk() {
        let sample = Path::new(r"G:\Users\Admin\Desktop\samsung\backup_SM-G955F_2026-12-20\sdcard\Download\superfreeze.tool.android_1000.apk");
        if !sample.exists() {
            return;
        }
        let root = std::env::temp_dir().join("apvm_sb_lifecycle_test");
        let _ = fs::remove_dir_all(&root);

        let meta = install_apk(&root, sample).unwrap();
        assert_eq!(meta.package, "superfreeze.tool.android");
        assert!(meta.has_icon);
        assert!(root.join("apps/superfreeze.tool.android/icon.ico").exists());

        let list = list_apps(&root);
        assert_eq!(list.len(), 1);

        let updated = set_allow_internet(&root, &meta.package, false).unwrap();
        assert!(!updated.allow_internet);

        remove_app(&root, &meta.package).unwrap();
        assert!(list_apps(&root).is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn keep_saves_preserves_user_data() {
        let root = std::env::temp_dir().join("apvm_sb_keep_saves_test");
        let _ = fs::remove_dir_all(&root);
        let pkg = "com.example.savegame";
        let dir = app_dir(&root, pkg).unwrap();
        fs::create_dir_all(dir.join("files")).unwrap();
        fs::create_dir_all(dir.join("shared_prefs")).unwrap();
        fs::create_dir_all(dir.join("custom_mods")).unwrap();
        fs::write(dir.join("files/save1.dat"), b"progress=99").unwrap();
        fs::write(dir.join("shared_prefs/prefs.json"), b"{\"sound\":false}").unwrap();
        fs::write(dir.join("custom_mods/patch.txt"), b"mod").unwrap();
        fs::write(dir.join("app.apk"), b"dummy-apk").unwrap();

        let saved = remove_app_keep_saves(&root, pkg).unwrap();
        assert!(!dir.exists());
        assert_eq!(fs::read(saved.join("files/save1.dat")).unwrap(), b"progress=99");
        assert_eq!(fs::read(saved.join("shared_prefs/prefs.json")).unwrap(), b"{\"sound\":false}");
        assert_eq!(fs::read(saved.join("custom_mods/patch.txt")).unwrap(), b"mod");
        assert!(!saved.join("app.apk").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_corrupt_png_for_ico() {
        assert!(png_to_ico(&[]).is_err());
        assert!(png_to_ico(b"not-a-png-at-all-1234567890").is_err());
    }
}
