//! Hybrid WebView / HTML5 APK runner using Windows' built-in Microsoft Edge (`--app` mode).
//! Zero bundled Chromium, isolated per-app `--user-data-dir`, path-traversal-safe extraction.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use zip::ZipArchive;

/// Extracts `assets/www/`, `assets/public/`, or `assets/*.html` safely into `sandbox_dir/www/`.
pub fn extract_web_assets(apk_path: &Path, sandbox_dir: &Path) -> Result<Option<PathBuf>, String> {
    let file = File::open(apk_path).map_err(|e| e.to_string())?;
    let mut archive = ZipArchive::new(file).map_err(|e| e.to_string())?;
    let web_root = sandbox_dir.join("www");
    let _ = fs::create_dir_all(&web_root);

    let mut extracted_count = 0usize;
    let mut index_candidate: Option<PathBuf> = None;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_string();
        let rel = if let Some(r) = name.strip_prefix("assets/www/") {
            Some(r)
        } else if let Some(r) = name.strip_prefix("assets/public/") {
            Some(r)
        } else if name.starts_with("assets/") && name.ends_with(".html") {
            name.strip_prefix("assets/")
        } else {
            None
        };
        let Some(rel_path) = rel else {
            continue;
        };

        // Guard against zip-slip / path traversal
        let clean_rel = rel_path
            .replace('\\', "/")
            .split('/')
            .filter(|s| !s.is_empty() && *s != "." && *s != "..")
            .collect::<Vec<_>>()
            .join("/");
        if clean_rel.is_empty() {
            continue;
        }

        let dest = web_root.join(&clean_rel);
        if let Some(parent) = dest.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let mut out = File::create(&dest).map_err(|e| e.to_string())?;
        io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
        extracted_count += 1;

        if clean_rel.eq_ignore_ascii_case("index.html")
            || (index_candidate.is_none() && clean_rel.to_ascii_lowercase().ends_with(".html"))
        {
            index_candidate = Some(dest);
        }
    }

    if extracted_count == 0 {
        return Ok(None);
    }
    Ok(index_candidate)
}

fn find_edge_exe() -> Option<PathBuf> {
    let candidates = [
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
    ];
    for c in candidates {
        let p = PathBuf::from(c);
        if p.exists() {
            return Some(p);
        }
    }
    None
}

/// Opens an extracted `index.html` inside a lean, isolated Edge `--app` window (phone portrait size).
pub fn launch_webview_app(entry_html: &Path, sandbox_dir: &Path) -> Result<String, String> {
    let abs = fs::canonicalize(entry_html).unwrap_or_else(|_| entry_html.to_path_buf());
    let file_url = format!(
        "file:///{}",
        abs.to_string_lossy()
            .trim_start_matches(r"\\?\")
            .replace('\\', "/")
    );
    let profile_dir = sandbox_dir.join("webview_profile");
    let _ = fs::create_dir_all(&profile_dir);

    if let Some(edge) = find_edge_exe() {
        Command::new(&edge)
            .arg(format!("--app={file_url}"))
            .arg(format!("--user-data-dir={}", profile_dir.display()))
            .arg("--window-size=440,860")
            .arg("--disable-extensions")
            .arg("--no-first-run")
            .arg("--no-default-browser-check")
            .spawn()
            .map_err(|e| format!("failed to launch Edge app window: {e}"))?;
        Ok(format!("Launched Edge WebView window: {file_url}"))
    } else {
        Err(format!(
            "Microsoft Edge not found; extracted HTML available at: {}",
            entry_html.display()
        ))
    }
}
