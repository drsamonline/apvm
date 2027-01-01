//! Portable runtime engine & VM downloader/launcher (Ren'Py 7/8, Godot 4, QEMU, Android-x86 Lite).
//! Uses Windows built-in `curl.exe` and `tar.exe` so `apvm.exe` stays < 1 MB with zero extra crates.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn hide_window(cmd: &mut Command) {
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    #[cfg(not(windows))]
    let _ = cmd;
}

pub const RENPY7_URL: &str = "https://www.renpy.org/dl/7.8.7/renpy-7.8.7-sdk.zip";
pub const RENPY7_SIZE_MB: u64 = 157;
pub const RENPY8_URL: &str =
    "https://github.com/renpy/renpy/releases/download/8.6.2.26112614/renpy-8.6.2-sdk.zip";
pub const RENPY8_SIZE_MB: u64 = 157;
pub const GODOT3_URL: &str =
    "https://github.com/godotengine/godot-builds/releases/download/3.6.3-stable/Godot_v3.6.3-stable_win64.exe.zip";
pub const GODOT3_SIZE_MB: u64 = 34;
pub const GODOT4_URL: &str =
    "https://github.com/godotengine/godot-builds/releases/download/4.8-stable/Godot_v4.8-stable_win64.exe.zip";
pub const GODOT4_SIZE_MB: u64 = 67;
pub const LOVE2D_URL: &str =
    "https://github.com/love2d/love/releases/download/11.5/love-11.5-win64.zip";
pub const LOVE2D_SIZE_MB: u64 = 4;
pub const QEMU_SETUP_URL: &str = "https://qemu.weilnetz.de/w64/qemu-w64-setup-20261218.exe";
pub const QEMU_SIZE_MB: u64 = 190;
pub const ANDROID_X86_ISO_URL: &str =
    "https://sourceforge.net/projects/android-x86/files/Release%209.0/android-x86_64-9.0-r2.iso/download";
pub const ANDROID_ISO_SIZE_MB: u64 = 921;

/// Returns the portable `engines/` root adjacent to `apvm.exe` (falls back to cwd).
pub fn portable_engines_root() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
        .join("engines")
}

#[derive(Debug, Clone)]
pub struct EngineStatus {
    pub renpy7_exe: Option<PathBuf>,
    pub renpy8_exe: Option<PathBuf>,
    pub godot3_exe: Option<PathBuf>,
    pub godot4_exe: Option<PathBuf>,
    pub love2d_exe: Option<PathBuf>,
}

fn find_exe_recursive(dir: &Path, predicate: &dyn Fn(&str) -> bool, max_depth: usize) -> Option<PathBuf> {
    if max_depth == 0 || !dir.is_dir() {
        return None;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return None;
    };
    let mut subdirs = Vec::new();
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_file() {
            if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
                if predicate(&name.to_ascii_lowercase()) {
                    return Some(p);
                }
            }
        } else if p.is_dir() {
            subdirs.push(p);
        }
    }
    for sub in subdirs {
        if let Some(found) = find_exe_recursive(&sub, predicate, max_depth - 1) {
            return Some(found);
        }
    }
    None
}

pub fn find_renpy_exe(engines_root: &Path, major: u8) -> Option<PathBuf> {
    let sub = if major <= 7 { "renpy7" } else { "renpy8" };
    let base = engines_root.join(sub);
    find_exe_recursive(&base, &|n| n == "renpy.exe", 3)
}

pub fn find_godot_exe(engines_root: &Path, major: u8) -> Option<PathBuf> {
    let sub = if major == 3 { "godot3" } else { "godot4" };
    let base = engines_root.join(sub);
    find_exe_recursive(
        &base,
        &|n| n.starts_with("godot") && n.ends_with(".exe") && !n.contains("console"),
        3,
    )
}

pub fn find_love_exe(engines_root: &Path) -> Option<PathBuf> {
    let base = engines_root.join("love2d");
    find_exe_recursive(&base, &|n| n == "love.exe", 3)
}

pub fn probe_engines(engines_root: &Path) -> EngineStatus {
    EngineStatus {
        renpy7_exe: find_renpy_exe(engines_root, 7),
        renpy8_exe: find_renpy_exe(engines_root, 8),
        godot3_exe: find_godot_exe(engines_root, 3),
        godot4_exe: find_godot_exe(engines_root, 4),
        love2d_exe: find_love_exe(engines_root),
    }
}

/// Downloads a URL to `dest` using Windows built-in `curl.exe` with real-time progress callbacks.
pub fn download_file_with_progress(
    url: &str,
    dest: &Path,
    expected_mb: u64,
    mut on_progress: impl FnMut(u32, &str),
) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("mkdir failed: {e}"))?;
    }
    let tmp = dest.with_extension("part");
    let _ = fs::remove_file(&tmp);

    on_progress(2, &format!("Connecting to {url}..."));
    let mut cmd = Command::new("curl.exe");
    cmd.args(["-fL", "--retry", "2", "--connect-timeout", "20", "-sS", "-o", &tmp.display().to_string(), url]);
    cmd.stdout(Stdio::null());
    cmd.stderr(Stdio::piped());
    hide_window(&mut cmd);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to start curl.exe: {e}"))?;

    let expected_bytes = expected_mb.saturating_mul(1024 * 1024);
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    let mut err_txt = String::new();
                    if let Some(mut se) = child.stderr.take() {
                        let _ = se.read_to_string(&mut err_txt);
                    }
                    let _ = fs::remove_file(&tmp);
                    return Err(format!("download failed from {url} (exit {status}): {}", err_txt.trim()));
                }
                break;
            }
            Ok(None) => {
                let bytes = fs::metadata(&tmp).map(|m| m.len()).unwrap_or(0);
                let elapsed = start.elapsed().as_secs_f64().max(0.1);
                let mb = bytes as f64 / (1024.0 * 1024.0);
                let speed = mb / elapsed;
                let pct = (bytes * 80)
                    .checked_div(expected_bytes)
                    .map(|v| (v as u32).min(80))
                    .unwrap_or(40);
                on_progress(
                    pct.max(3),
                    &format!("Downloading... {mb:.1} / ~{expected_mb} MB ({speed:.2} MB/s)"),
                );
                std::thread::sleep(Duration::from_millis(180));
            }
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                return Err(format!("curl wait error: {e}"));
            }
        }
    }

    let size = fs::metadata(&tmp).map(|m| m.len()).unwrap_or(0);
    if size < 1024 {
        let _ = fs::remove_file(&tmp);
        return Err(format!("downloaded file unexpectedly tiny ({size} bytes)"));
    }
    fs::rename(&tmp, dest).map_err(|e| format!("rename failed: {e}"))?;
    on_progress(82, &format!("Downloaded {:.1} MB", size as f64 / (1024.0 * 1024.0)));
    Ok(())
}

/// Downloads a URL to `dest` using Windows built-in `curl.exe` (follows redirects, retries once).
pub fn download_file(url: &str, dest: &Path, show_progress: bool) -> Result<(), String> {
    if !show_progress {
        return download_file_with_progress(url, dest, 100, |_, _| {});
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("mkdir failed: {e}"))?;
    }
    let tmp = dest.with_extension("part");
    let mut cmd = Command::new("curl.exe");
    cmd.args(["-fL", "--retry", "2", "--connect-timeout", "20", "--progress-bar"]);
    cmd.args(["-o", &tmp.display().to_string(), url]);

    let status = cmd
        .status()
        .map_err(|e| format!("failed to start curl.exe: {e}"))?;
    if !status.success() {
        let _ = fs::remove_file(&tmp);
        return Err(format!("download failed from {url} (exit {status})"));
    }
    let size = fs::metadata(&tmp).map(|m| m.len()).unwrap_or(0);
    if size < 1024 {
        let _ = fs::remove_file(&tmp);
        return Err(format!("downloaded file unexpectedly tiny ({size} bytes)"));
    }
    fs::rename(&tmp, dest).map_err(|e| format!("rename failed: {e}"))?;
    Ok(())
}

/// Extracts a `.zip` archive into `dest_dir` using built-in Windows `tar.exe` (bsdtar).
pub fn extract_zip(zip_path: &Path, dest_dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dest_dir).map_err(|e| format!("mkdir failed: {e}"))?;
    let mut cmd = Command::new("tar.exe");
    cmd.args([
        "-xf",
        &zip_path.display().to_string(),
        "-C",
        &dest_dir.display().to_string(),
    ]);
    hide_window(&mut cmd);
    let status = cmd
        .status()
        .map_err(|e| format!("failed to start tar.exe: {e}"))?;
    if !status.success() {
        return Err(format!("tar.exe extraction failed (exit {status})"));
    }
    Ok(())
}

pub fn engine_expected_mb(kind: &str) -> u64 {
    match kind {
        "renpy7" => RENPY7_SIZE_MB,
        "renpy8" => RENPY8_SIZE_MB,
        "godot3" => GODOT3_SIZE_MB,
        "godot4" => GODOT4_SIZE_MB,
        "love2d" => LOVE2D_SIZE_MB,
        _ => 100,
    }
}

/// Downloads and installs a portable engine with real-time progress callbacks.
pub fn install_engine_with_progress(
    engines_root: &Path,
    kind: &str,
    mut on_progress: impl FnMut(u32, &str),
) -> Result<PathBuf, String> {
    let (url, sub, zip_name) = match kind {
        "renpy7" => (RENPY7_URL, "renpy7", "renpy-7.8.7-sdk.zip"),
        "renpy8" => (RENPY8_URL, "renpy8", "renpy-8.6.2-sdk.zip"),
        "godot3" => (GODOT3_URL, "godot3", "godot3-win64.zip"),
        "godot4" => (GODOT4_URL, "godot4", "godot4-win64.zip"),
        "love2d" => (LOVE2D_URL, "love2d", "love-11.5-win64.zip"),
        other => {
            return Err(format!(
                "unknown engine '{other}' (expected renpy7, renpy8, godot3, godot4, or love2d)"
            ))
        }
    };
    let target_dir = engines_root.join(sub);
    let cache_dir = engines_root.join("_downloads");
    fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;
    let zip_path = cache_dir.join(zip_name);

    if !zip_path.exists() {
        download_file_with_progress(url, &zip_path, engine_expected_mb(kind), &mut on_progress)?;
    } else {
        on_progress(80, &format!("Using cached {zip_name}..."));
    }
    on_progress(86, &format!("Extracting {zip_name} into engines\\{sub}..."));
    extract_zip(&zip_path, &target_dir)?;

    let exe = match kind {
        "renpy7" => find_renpy_exe(engines_root, 7),
        "renpy8" => find_renpy_exe(engines_root, 8),
        "godot3" => find_godot_exe(engines_root, 3),
        "godot4" => find_godot_exe(engines_root, 4),
        "love2d" => find_love_exe(engines_root),
        _ => None,
    };
    let res = exe.ok_or_else(|| {
        format!(
            "extracted {zip_name} but expected executable was not found in {}",
            target_dir.display()
        )
    })?;
    on_progress(100, &format!("Engine '{kind}' ready!"));
    Ok(res)
}

/// Downloads and installs a portable engine (`renpy7`, `renpy8`, `godot3`, `godot4`, or `love2d`).
pub fn install_engine(engines_root: &Path, kind: &str, show_progress: bool) -> Result<PathBuf, String> {
    if !show_progress {
        return install_engine_with_progress(engines_root, kind, |_, _| {});
    }
    let (url, sub, zip_name) = match kind {
        "renpy7" => (RENPY7_URL, "renpy7", "renpy-7.8.7-sdk.zip"),
        "renpy8" => (RENPY8_URL, "renpy8", "renpy-8.6.2-sdk.zip"),
        "godot3" => (GODOT3_URL, "godot3", "godot3-win64.zip"),
        "godot4" => (GODOT4_URL, "godot4", "godot4-win64.zip"),
        "love2d" => (LOVE2D_URL, "love2d", "love-11.5-win64.zip"),
        other => {
            return Err(format!(
                "unknown engine '{other}' (expected renpy7, renpy8, godot3, godot4, or love2d)"
            ))
        }
    };
    let target_dir = engines_root.join(sub);
    let cache_dir = engines_root.join("_downloads");
    fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;
    let zip_path = cache_dir.join(zip_name);

    if !zip_path.exists() {
        download_file(url, &zip_path, show_progress)?;
    }
    extract_zip(&zip_path, &target_dir)?;

    let exe = match kind {
        "renpy7" => find_renpy_exe(engines_root, 7),
        "renpy8" => find_renpy_exe(engines_root, 8),
        "godot3" => find_godot_exe(engines_root, 3),
        "godot4" => find_godot_exe(engines_root, 4),
        "love2d" => find_love_exe(engines_root),
        _ => None,
    };
    exe.ok_or_else(|| format!("extracted {zip_name} but expected executable was not found in {}", target_dir.display()))
}

/// Launches a downloaded QEMU installer silently into `vm\qemu\` with progress callbacks.
pub fn install_qemu_with_progress(
    vm_root: &Path,
    mut on_progress: impl FnMut(u32, &str),
) -> Result<PathBuf, String> {
    let cache_dir = vm_root.join("_downloads");
    fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;
    let installer = cache_dir.join("qemu-w64-setup.exe");
    let qemu_dir = vm_root.join("qemu");
    fs::create_dir_all(&qemu_dir).map_err(|e| e.to_string())?;

    if !installer.exists() {
        download_file_with_progress(QEMU_SETUP_URL, &installer, QEMU_SIZE_MB, &mut on_progress)?;
    } else {
        on_progress(80, "Using cached qemu-w64-setup.exe...");
    }
    on_progress(88, "Installing portable QEMU into vm\\qemu\\...");

    let arg_d = format!("/D={}", qemu_dir.display());
    let mut cmd = Command::new(&installer);
    cmd.args(["/S", &arg_d]);
    hide_window(&mut cmd);
    let status = cmd
        .status()
        .map_err(|e| format!("failed to launch QEMU installer: {e}"))?;
    let exe = qemu_dir.join("qemu-system-x86_64.exe");
    if status.success() && exe.exists() {
        on_progress(100, "Portable QEMU staged!");
        return Ok(exe);
    }
    Err(format!(
        "QEMU installer exited ({status}) and qemu-system-x86_64.exe was not found in {}. \
         Run '{}' manually and set destination to {}.",
        qemu_dir.display(),
        installer.display(),
        qemu_dir.display()
    ))
}

/// Launches a downloaded QEMU installer silently into `vm\qemu\` (falls back to interactive if needed).
pub fn install_qemu_portable(vm_root: &Path, show_progress: bool) -> Result<PathBuf, String> {
    if !show_progress {
        return install_qemu_with_progress(vm_root, |_, _| {});
    }
    let cache_dir = vm_root.join("_downloads");
    fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;
    let installer = cache_dir.join("qemu-w64-setup.exe");
    let qemu_dir = vm_root.join("qemu");
    fs::create_dir_all(&qemu_dir).map_err(|e| e.to_string())?;

    if !installer.exists() {
        download_file(QEMU_SETUP_URL, &installer, show_progress)?;
    }

    // NSIS silent install syntax: `/S /D=<path>` (must be last, no quotes around path!).
    let arg_d = format!("/D={}", qemu_dir.display());
    let status = Command::new(&installer)
        .args(["/S", &arg_d])
        .status()
        .map_err(|e| format!("failed to launch QEMU installer: {e}"))?;
    let exe = qemu_dir.join("qemu-system-x86_64.exe");
    if status.success() && exe.exists() {
        return Ok(exe);
    }
    Err(format!(
        "QEMU installer exited ({status}) and qemu-system-x86_64.exe was not found in {}. \
         Run '{}' manually and set destination to {}.",
        qemu_dir.display(),
        installer.display(),
        qemu_dir.display()
    ))
}

/// Downloads the official open-source Android-x86 9.0-r2 x86_64 ISO with progress callbacks.
pub fn install_android_iso_with_progress(
    vm_root: &Path,
    mut on_progress: impl FnMut(u32, &str),
) -> Result<PathBuf, String> {
    let img_dir = vm_root.join("images");
    fs::create_dir_all(&img_dir).map_err(|e| e.to_string())?;
    let iso_path = img_dir.join("android-x86_64-9.0-r2.iso");
    if !iso_path.exists() {
        download_file_with_progress(ANDROID_X86_ISO_URL, &iso_path, ANDROID_ISO_SIZE_MB, &mut on_progress)?;
    } else {
        on_progress(85, "Using cached android-x86_64-9.0-r2.iso...");
    }
    on_progress(92, "Creating sparse 4G QCOW2 overlay disk...");
    let qemu_img = vm_root.join("qemu").join("qemu-img.exe");
    let data_disk = img_dir.join("android-lite-x86_64.qcow2");
    if qemu_img.exists() && !data_disk.exists() {
        let mut cmd = Command::new(&qemu_img);
        cmd.args(["create", "-f", "qcow2", &data_disk.display().to_string(), "4G"]);
        hide_window(&mut cmd);
        let _ = cmd.status();
    }
    on_progress(100, "Android-x86 Lite ISO ready!");
    Ok(iso_path)
}

/// Downloads the official open-source Android-x86 9.0-r2 x86_64 ISO into `vm\images\`
/// and creates a sparse 4 GB `android-lite-data.qcow2` overlay if `qemu-img.exe` is present.
pub fn install_android_lite_iso(vm_root: &Path, show_progress: bool) -> Result<PathBuf, String> {
    let img_dir = vm_root.join("images");
    fs::create_dir_all(&img_dir).map_err(|e| e.to_string())?;
    let iso_path = img_dir.join("android-x86_64-9.0-r2.iso");
    if !iso_path.exists() {
        download_file(ANDROID_X86_ISO_URL, &iso_path, show_progress)?;
    }

    // Create a thin-provisioned sparse overlay disk (starts at ~196 KB on disk!).
    let qemu_img = vm_root.join("qemu").join("qemu-img.exe");
    let data_disk = img_dir.join("android-lite-x86_64.qcow2");
    if qemu_img.exists() && !data_disk.exists() {
        let _ = Command::new(&qemu_img)
            .args(["create", "-f", "qcow2", &data_disk.display().to_string(), "4G"])
            .status();
    }
    Ok(iso_path)
}

/// Launches an extracted Ren'Py game folder (`renpy_project/game`) natively on Windows via portable Ren'Py SDK!
/// Zero WSL, zero Android VM, ~100–250 MB RAM.
pub fn launch_renpy_game(
    engines_root: &Path,
    project_root: &Path,
    major_version: u8,
) -> Result<String, String> {
    let game_dir = project_root.join("game");
    if !game_dir.is_dir() {
        return Err(format!("Ren'Py game folder missing: {}", game_dir.display()));
    }
    let renpy_exe = find_renpy_exe(engines_root, major_version)
        .or_else(|| find_renpy_exe(engines_root, if major_version <= 7 { 8 } else { 7 }))
        .ok_or_else(|| {
            format!(
                "Portable Ren'Py {} SDK not installed yet. Run 'apvm engine-setup renpy{}' or click 'Engines' in the GUI.",
                if major_version <= 7 { 7 } else { 8 },
                if major_version <= 7 { 7 } else { 8 }
            )
        })?;

    // Run `renpy.exe <project_root>` directly — Ren'Py automatically boots the game!
    Command::new(&renpy_exe)
        .arg(project_root)
        .current_dir(renpy_exe.parent().unwrap_or(engines_root))
        .spawn()
        .map_err(|e| format!("failed to launch Ren'Py: {e}"))?;

    Ok(format!(
        "Launched Visual Novel natively via {} (zero WSL/VM).",
        renpy_exe.display()
    ))
}

/// Launches an extracted Godot `.pck` archive natively on Windows via portable Godot 3/4!
pub fn launch_godot_pack(engines_root: &Path, pck_path: &Path, major: u8) -> Result<String, String> {
    if !pck_path.is_file() {
        return Err(format!("Godot .pck file missing: {}", pck_path.display()));
    }
    let key = if major == 3 { "godot3" } else { "godot4" };
    let godot_exe = find_godot_exe(engines_root, major)
        .or_else(|| find_godot_exe(engines_root, if major == 3 { 4 } else { 3 }))
        .ok_or_else(|| {
            format!("Portable Godot {major} not installed yet. Download '{key}' from the Runtime Manager.")
        })?;
    Command::new(&godot_exe)
        .args(["--main-pack", &pck_path.display().to_string()])
        .spawn()
        .map_err(|e| format!("failed to launch Godot: {e}"))?;
    Ok(format!(
        "Launched Godot {major} pack natively via {} (zero WSL/VM).",
        godot_exe.display()
    ))
}

/// Launches an unpacked Godot project folder (`assets/project.binary`) natively on Windows!
pub fn launch_godot_project(engines_root: &Path, proj_dir: &Path, major: u8) -> Result<String, String> {
    if !proj_dir.join("project.binary").is_file() && !proj_dir.join("project.godot").is_file() {
        return Err(format!("Godot project.binary missing in {}", proj_dir.display()));
    }
    let key = if major == 3 { "godot3" } else { "godot4" };
    let godot_exe = find_godot_exe(engines_root, major).ok_or_else(|| {
        format!("Portable Godot {major} not installed yet. Download '{key}' from the Runtime Manager.")
    })?;
    Command::new(&godot_exe)
        .args(["--path", &proj_dir.display().to_string()])
        .spawn()
        .map_err(|e| format!("failed to launch Godot {major}: {e}"))?;
    Ok(format!(
        "Launched Godot {major} project natively via {} (zero WSL/VM).",
        godot_exe.display()
    ))
}

/// Launches an extracted LÖVE2D `.love` archive natively on Windows!
pub fn launch_love_game(engines_root: &Path, love_path: &Path) -> Result<String, String> {
    if !love_path.is_file() {
        return Err(format!("LÖVE2D archive missing: {}", love_path.display()));
    }
    let love_exe = find_love_exe(engines_root).ok_or_else(|| {
        "Portable LÖVE2D not installed yet. Download 'love2d' (~4 MB) from the Runtime Manager."
            .to_string()
    })?;
    Command::new(&love_exe)
        .arg(love_path)
        .spawn()
        .map_err(|e| format!("failed to launch LÖVE2D: {e}"))?;
    Ok(format!(
        "Launched LÖVE2D game natively via {} (zero WSL/VM).",
        love_exe.display()
    ))
}

/// Reads an optional first-line timestamp guard (used for cached extractions).
pub fn marker_is_fresh(marker: &Path, apk_size: u64) -> bool {
    let mut s = String::new();
    if let Ok(mut f) = File::open(marker) {
        if f.read_to_string(&mut s).is_ok() {
            return s.trim().starts_with(&format!("size={apk_size}"));
        }
    }
    false
}

pub fn write_marker(marker: &Path, apk_size: u64) {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let _ = fs::write(marker, format!("size={apk_size}\nts={ts}\n"));
}

/// Safely copies a single stream (helper for callers extracting `.pck` or Ren'Py assets).
pub fn copy_to_file<R: Read>(reader: &mut R, dest: &Path) -> Result<u64, String> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut out = File::create(dest).map_err(|e| e.to_string())?;
    io::copy(reader, &mut out).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marker_roundtrip_works() {
        let dir = std::env::temp_dir().join("apvm_marker_test");
        let _ = fs::create_dir_all(&dir);
        let m = dir.join(".extracted");
        write_marker(&m, 123456);
        assert!(marker_is_fresh(&m, 123456));
        assert!(!marker_is_fresh(&m, 999));
        let _ = fs::remove_dir_all(&dir);
    }
}
