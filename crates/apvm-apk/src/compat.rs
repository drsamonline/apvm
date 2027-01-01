//! Pre-flight APK inspection, engine detection, and Tier A/B/C/D compatibility scoring.

use crate::arsc::{parse_arsc, ResourceTable};
use crate::axml::{parse_axml, AttrValue, XmlElement};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use zip::ZipArchive;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManifestInfo {
    pub package: String,
    pub version_name: Option<String>,
    pub version_code: Option<u32>,
    pub min_sdk: Option<u32>,
    pub target_sdk: Option<u32>,
    pub launcher_activity: Option<String>,
    pub permissions: Vec<String>,
    pub features: Vec<String>,
    pub debuggable: bool,
    pub uses_cleartext_traffic: Option<bool>,
    pub has_application_label_ref: bool,
    pub has_application_icon_ref: bool,
    pub app_label: Option<String>,
    pub app_icon_path: Option<String>,
    pub label_res_id: Option<u32>,
    pub icon_res_id: Option<u32>,
    pub activity_count: usize,
    pub service_count: usize,
    pub receiver_count: usize,
    pub provider_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DexInfo {
    pub count: usize,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NativeInfo {
    pub abis: Vec<String>,
    pub so_count: usize,
    pub total_so_bytes: u64,
    pub notable_libs: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CompatTier {
    /// Pure Java/Kotlin XML Views — best candidate for Tier 1 direct native runtime.
    A,
    /// Hybrid WebView / Cordova / Capacitor — Tier 1 with built-in Edge WebView2 host.
    B,
    /// Heavy NDK / Compose / Flutter / Unity / RN — requires optional Tier 2 MicroVM fallback.
    C,
    /// Blocked by hardware attestation, DRM, or ARM64-only heavy engine on low-RAM dual-core x64.
    D,
}

impl CompatTier {
    pub fn label(self) -> &'static str {
        match self {
            CompatTier::A => "Tier A — Native Direct (Zero VM)",
            CompatTier::B => "Tier B — Hybrid WebView (Edge WebView2)",
            CompatTier::C => "Tier C — MicroVM Fallback (Optional Tier 2)",
            CompatTier::D => "Tier D — Unsupported on 4 GB Dual-Core Host",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApkReport {
    pub file_path: String,
    pub file_size_bytes: u64,
    pub total_entries: usize,
    pub manifest: ManifestInfo,
    pub dex: DexInfo,
    pub native: NativeInfo,
    pub layout_xml_count: usize,
    pub web_asset_count: usize,
    pub has_resources_arsc: bool,
    pub detected_engines: Vec<String>,
    pub detected_flags: Vec<String>,
    pub renpy_version: Option<String>,
    pub unity_backend: Option<String>,
    pub godot_major: Option<u8>,
    pub godot_has_project_binary: bool,
    pub godot_pck_paths: Vec<String>,
    pub love_paths: Vec<String>,
    #[serde(default)]
    pub bundle_format: String,
    #[serde(default)]
    pub split_apk_count: usize,
    #[serde(default)]
    pub obb_count: usize,
    #[serde(default)]
    pub signer_info: Option<String>,
    pub tier: CompatTier,
    pub tier_label: String,
    pub estimated_ram_mb: String,
    pub reasons: Vec<String>,
    pub warnings: Vec<String>,
}

/// Compact pure-Rust SHA-256 (FIPS 180-4) with zero external crates.
fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
        0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[i * 4], chunk[i * 4 + 1], chunk[i * 4 + 2], chunk[i * 4 + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        for (hv, v) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *hv = hv.wrapping_add(v);
        }
    }
    let mut out = String::with_capacity(64);
    for hv in h {
        out.push_str(&format!("{hv:08x}"));
    }
    out
}

fn find_launcher_activity(app: &XmlElement) -> Option<String> {
    for child in &app.children {
        if child.name != "activity" && child.name != "activity-alias" {
            continue;
        }
        let mut has_main = false;
        let mut has_launcher = false;
        for sub in &child.children {
            if sub.name == "intent-filter" {
                let mut f_main = false;
                let mut f_launcher = false;
                for item in &sub.children {
                    if item.name == "action"
                        && item.attr_str("name") == Some("android.intent.action.MAIN")
                    {
                        f_main = true;
                    }
                    if item.name == "category"
                        && item.attr_str("name") == Some("android.intent.category.LAUNCHER")
                    {
                        f_launcher = true;
                    }
                }
                if f_main && f_launcher {
                    has_main = true;
                    has_launcher = true;
                }
            }
        }
        if has_main && has_launcher {
            return child.attr_str("name").map(|s| s.to_string());
        }
    }
    None
}

fn extract_manifest(root: &XmlElement) -> ManifestInfo {
    let package = root.attr_str("package").unwrap_or("unknown").to_string();
    let version_name = root.attr_str("versionName").map(|s| s.to_string());
    let version_code = root.attr_u32("versionCode");

    let mut min_sdk = None;
    let mut target_sdk = None;
    let mut permissions = Vec::new();
    let mut features = Vec::new();
    let mut launcher_activity = None;
    let mut debuggable = false;
    let mut uses_cleartext_traffic = None;
    let mut has_application_label_ref = false;
    let mut has_application_icon_ref = false;
    let mut app_label = None;
    let mut label_res_id = None;
    let mut icon_res_id = None;
    let mut activity_count = 0usize;
    let mut service_count = 0usize;
    let mut receiver_count = 0usize;
    let mut provider_count = 0usize;

    for child in &root.children {
        match child.name.as_str() {
            "uses-sdk" => {
                min_sdk = child.attr_u32("minSdkVersion");
                target_sdk = child.attr_u32("targetSdkVersion");
            }
            "uses-permission" | "uses-permission-sdk-23" => {
                if let Some(p) = child.attr_str("name") {
                    permissions.push(p.to_string());
                }
            }
            "uses-feature" => {
                if let Some(f) = child.attr_str("name") {
                    features.push(f.to_string());
                }
            }
            "application" => {
                debuggable = child.attr_bool("debuggable").unwrap_or(false);
                uses_cleartext_traffic = child.attr_bool("usesCleartextTraffic");
                has_application_label_ref = child.attr("label").is_some();
                has_application_icon_ref = child.attr("icon").is_some();
                if let Some(lbl) = child.attr("label") {
                    match &lbl.value {
                        AttrValue::String(s) => app_label = Some(s.clone()),
                        AttrValue::Reference(id) => label_res_id = Some(*id),
                        _ => {}
                    }
                }
                if let Some(ic) = child.attr("icon") {
                    if let AttrValue::Reference(id) = ic.value {
                        icon_res_id = Some(id);
                    }
                }
                launcher_activity = find_launcher_activity(child);

                for c in &child.children {
                    match c.name.as_str() {
                        "activity" | "activity-alias" => activity_count += 1,
                        "service" => service_count += 1,
                        "receiver" => receiver_count += 1,
                        "provider" => provider_count += 1,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    permissions.sort();
    permissions.dedup();
    features.sort();
    features.dedup();

    ManifestInfo {
        package,
        version_name,
        version_code,
        min_sdk,
        target_sdk,
        launcher_activity,
        permissions,
        features,
        debuggable,
        uses_cleartext_traffic,
        has_application_label_ref,
        has_application_icon_ref,
        app_label,
        app_icon_path: None,
        label_res_id,
        icon_res_id,
        activity_count,
        service_count,
        receiver_count,
        provider_count,
    }
}

/// Inspects an `.apk`, `.xapk`, `.apks`, or `.apkm` file on disk and returns a full compatibility & metadata report.
pub fn inspect_apk(path: impl AsRef<Path>) -> Result<ApkReport, Box<dyn std::error::Error>> {
    let path_ref = path.as_ref();
    let file = File::open(path_ref)?;
    let file_size_bytes = file.metadata()?.len();
    let mut archive = ZipArchive::new(file)?;

    // Check if this is a standard APK or a split/XAPK/APKS/APKM bundle
    if archive.by_name("AndroidManifest.xml").is_err() {
        return inspect_split_bundle(path_ref, file_size_bytes, &mut archive);
    }

    inspect_single_apk_archive(path_ref, file_size_bytes, &mut archive, "APK", 0, 0)
}

fn inspect_split_bundle(
    path_ref: &Path,
    file_size_bytes: u64,
    archive: &mut ZipArchive<File>,
) -> Result<ApkReport, Box<dyn std::error::Error>> {
    let ext = path_ref
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let mut format = match ext.as_str() {
        "xapk" => "XAPK",
        "apks" => "APKS",
        "apkm" => "APKM",
        _ => "APK-Bundle",
    };

    let mut base_apk_name: Option<String> = None;
    let mut best_apk_size: u64 = 0;
    let mut split_apk_count = 0usize;
    let mut obb_count = 0usize;
    let mut extra_abis = BTreeSet::new();
    let mut has_manifest_json = false;

    for i in 0..archive.len() {
        let entry = archive.by_index_raw(i)?;
        let name = entry.name();
        let lower = name.to_ascii_lowercase();
        let size = entry.size();

        if lower == "manifest.json" {
            has_manifest_json = true;
        } else if lower.ends_with(".obb") {
            obb_count += 1;
        } else if lower.ends_with(".apk") {
            split_apk_count += 1;
            let file_only = lower.rsplit('/').next().unwrap_or(&lower);
            for abi in ["arm64-v8a", "armeabi-v7a", "armeabi", "x86_64", "x86"] {
                if file_only.contains(&abi.replace('-', "_")) || file_only.contains(abi) {
                    extra_abis.insert(abi.to_string());
                }
            }
            let is_base = file_only == "base.apk"
                || file_only == "base-master.apk"
                || (!file_only.starts_with("config.")
                    && !file_only.starts_with("split_config.")
                    && size > best_apk_size);
            if file_only == "base.apk" || file_only == "base-master.apk" {
                base_apk_name = Some(name.to_string());
                best_apk_size = u64::MAX;
            } else if (is_base && best_apk_size != u64::MAX) || base_apk_name.is_none() {
                base_apk_name = Some(name.to_string());
                best_apk_size = size;
            }
        }
    }

    if has_manifest_json && format == "APK-Bundle" {
        format = "XAPK";
    }

    let base_name = base_apk_name
        .ok_or("AndroidManifest.xml not found, and no base .apk found inside bundle")?;

    let tmp_path = std::env::temp_dir().join(format!(
        "apvm_inspect_{}_{}.apk",
        std::process::id(),
        file_size_bytes
    ));
    {
        let mut entry = archive.by_name(&base_name)?;
        let mut out = File::create(&tmp_path)?;
        std::io::copy(&mut entry, &mut out)?;
    }

    let res = (|| -> Result<ApkReport, Box<dyn std::error::Error>> {
        let f = File::open(&tmp_path)?;
        let mut inner = ZipArchive::new(f)?;
        let mut report = inspect_single_apk_archive(
            path_ref,
            file_size_bytes,
            &mut inner,
            format,
            split_apk_count,
            obb_count,
        )?;
        for abi in extra_abis {
            if !report.native.abis.contains(&abi) {
                report.native.abis.push(abi);
            }
        }
        report.native.abis.sort();
        if split_apk_count > 1 || obb_count > 0 {
            report.reasons.push(format!(
                "Packaged as {format} bundle ({split_apk_count} APK(s), {obb_count} OBB expansion file(s))."
            ));
        }
        Ok(report)
    })();

    let _ = std::fs::remove_file(&tmp_path);
    res
}

fn inspect_single_apk_archive(
    path_ref: &Path,
    file_size_bytes: u64,
    archive: &mut ZipArchive<File>,
    bundle_format: &str,
    split_apk_count: usize,
    obb_count: usize,
) -> Result<ApkReport, Box<dyn std::error::Error>> {

    // Parse AndroidManifest.xml
    let mut manifest_bytes = Vec::new();
    {
        let mut entry = archive
            .by_name("AndroidManifest.xml")
            .map_err(|_| "AndroidManifest.xml not found in APK")?;
        entry.read_to_end(&mut manifest_bytes)?;
    }
    let manifest_root = parse_axml(&manifest_bytes)?;
    let mut manifest = extract_manifest(&manifest_root);

    // Optional resources.arsc parsing to resolve label, icon, and true layout count (even under R8 shortening)
    let arsc_table: Option<ResourceTable> = match archive.by_name("resources.arsc") {
        Ok(mut e) => {
            let mut buf = Vec::with_capacity(e.size() as usize);
            if e.read_to_end(&mut buf).is_ok() {
                parse_arsc(&buf).ok()
            } else {
                None
            }
        }
        Err(_) => None,
    };

    if let Some(ref table) = arsc_table {
        if manifest.app_label.is_none() {
            if let Some(id) = manifest.label_res_id {
                manifest.app_label = table.resolve_string(id);
            }
        }
        if let Some(id) = manifest.icon_res_id {
            manifest.app_icon_path = table.resolve_icon_path(id);
        }
    }

    let total_entries = archive.len();
    let mut dex_count = 0usize;
    let mut dex_bytes = 0u64;
    let mut abis = BTreeSet::new();
    let mut so_count = 0usize;
    let mut total_so_bytes = 0u64;
    let mut notable_libs = BTreeSet::new();
    let mut layout_xml_count = 0usize;
    let mut web_asset_count = 0usize;
    let mut has_resources_arsc = false;
    let mut engines = BTreeSet::new();
    let mut flags = BTreeSet::new();
    let mut renpy_version: Option<String> = None;
    let mut unity_backend: Option<String> = None;
    let mut godot_major: Option<u8> = None;
    let mut godot_has_project_binary = false;
    let mut godot_pck_paths: Vec<String> = Vec::new();
    let mut love_paths: Vec<String> = Vec::new();
    let mut has_renpy_script_ver = false;
    let mut signer_entry: Option<String> = None;

    for i in 0..total_entries {
        let entry = archive.by_index_raw(i)?;
        let name = entry.name();
        let size = entry.size();

        if name == "resources.arsc" {
            has_resources_arsc = true;
        } else if name.ends_with(".dex") && !name.contains('/') {
            dex_count += 1;
            dex_bytes += size;
        } else if name.starts_with("res/layout") && name.ends_with(".xml") {
            layout_xml_count += 1;
        } else if name.starts_with("assets/www/")
            || name.starts_with("assets/public/")
            || name.ends_with("cordova.js")
            || name.ends_with("rpg_core.js")
            || name.ends_with("rmmz_core.js")
            || name.ends_with("c2runtime.js")
            || name.ends_with("c3runtime.js")
            || name.ends_with("phaser.min.js")
            || name.ends_with("phaser.js")
            || name.ends_with("pixi.min.js")
            || name.ends_with("pixi.js")
            || name.ends_with("three.min.js")
            || name.ends_with("playcanvas-stable.min.js")
            || name.contains("gdjs")
            || (name.starts_with("assets/") && name.ends_with(".html"))
        {
            web_asset_count += 1;
            if name.ends_with("index.html") || name.ends_with("cordova.js") {
                engines.insert("WebView / Hybrid (HTML5)".to_string());
            }
            if name.ends_with("rpg_core.js") {
                engines.insert("RPG Maker MV (HTML5)".to_string());
            } else if name.ends_with("rmmz_core.js") {
                engines.insert("RPG Maker MZ (HTML5)".to_string());
            } else if name.ends_with("c2runtime.js") || name.ends_with("c3runtime.js") {
                engines.insert("Construct (HTML5)".to_string());
            } else if name.contains("/tyrano/") || name.ends_with("tyrano.js") {
                engines.insert("TyranoScript (VN)".to_string());
            } else if name.ends_with("phaser.min.js") || name.ends_with("phaser.js") {
                engines.insert("Phaser (HTML5)".to_string());
            } else if name.ends_with("pixi.min.js") || name.ends_with("pixi.js") {
                engines.insert("PixiJS (HTML5)".to_string());
            } else if name.contains("gdjs") {
                engines.insert("GDevelop (HTML5)".to_string());
            } else if name.ends_with("three.min.js") {
                engines.insert("Three.js (HTML5)".to_string());
            } else if name.ends_with("playcanvas-stable.min.js") {
                engines.insert("PlayCanvas (HTML5)".to_string());
            }
        } else if name.starts_with("lib/") && name.ends_with(".so") {
            let parts: Vec<&str> = name.split('/').collect();
            if parts.len() >= 3 {
                abis.insert(parts[1].to_string());
                let lib_file = parts[parts.len() - 1];
                so_count += 1;
                total_so_bytes += size;
                match lib_file {
                    "libflutter.so" | "libapp.so" => {
                        engines.insert("Flutter".to_string());
                        notable_libs.insert(lib_file.to_string());
                    }
                    "libunity.so" => {
                        engines.insert("Unity".to_string());
                        notable_libs.insert(lib_file.to_string());
                    }
                    "libil2cpp.so" => {
                        engines.insert("Unity".to_string());
                        unity_backend = Some("IL2CPP".to_string());
                        notable_libs.insert(lib_file.to_string());
                    }
                    "libmonobdwgc-2.0.so" | "libmono-native.so" => {
                        if unity_backend.is_none() {
                            unity_backend = Some("Mono".to_string());
                        }
                        notable_libs.insert(lib_file.to_string());
                    }
                    "libUE4.so" | "libUnreal.so" => {
                        engines.insert("Unreal Engine".to_string());
                        notable_libs.insert(lib_file.to_string());
                    }
                    "libreactnativejni.so" | "libhermes.so" => {
                        engines.insert("React Native".to_string());
                        notable_libs.insert(lib_file.to_string());
                    }
                    "libgodot_android.so" => {
                        engines.insert("Godot".to_string());
                        notable_libs.insert(lib_file.to_string());
                    }
                    "liblove.so" => {
                        engines.insert("LÖVE2D".to_string());
                        notable_libs.insert(lib_file.to_string());
                    }
                    "libyoyo.so" => {
                        engines.insert("GameMaker".to_string());
                        notable_libs.insert(lib_file.to_string());
                    }
                    "libdmengine.so" => {
                        engines.insert("Defold".to_string());
                        notable_libs.insert(lib_file.to_string());
                    }
                    "libgdx.so" | "libgdx-box2d.so" => {
                        engines.insert("LibGDX".to_string());
                        notable_libs.insert(lib_file.to_string());
                    }
                    "libmonodroid.so" | "libxamarin-app.so" => {
                        engines.insert("Xamarin / .NET MAUI".to_string());
                        notable_libs.insert(lib_file.to_string());
                    }
                    "librenpython.so" => {
                        engines.insert("Ren'Py".to_string());
                        notable_libs.insert(lib_file.to_string());
                    }
                    "libeasyrpg.so" | "libmkxp.so" => {
                        engines.insert("RPG Maker (EasyRPG/MKXP)".to_string());
                        notable_libs.insert(lib_file.to_string());
                    }
                    "libCore.so" => {
                        engines.insert("Adobe AIR".to_string());
                        notable_libs.insert(lib_file.to_string());
                    }
                    "libcorona.so" => {
                        engines.insert("Solar2D (Corona)".to_string());
                        notable_libs.insert(lib_file.to_string());
                    }
                    "libSDL2.so" => {
                        engines.insert("SDL2 Native".to_string());
                        notable_libs.insert(lib_file.to_string());
                    }
                    "libMMFRuntime.so" => {
                        engines.insert("Clickteam Fusion".to_string());
                        notable_libs.insert(lib_file.to_string());
                    }
                    "libmonogame.so" => {
                        engines.insert("MonoGame / FNA".to_string());
                        notable_libs.insert(lib_file.to_string());
                    }
                    "libmagisk.so" | "libmagiskinit.so" | "libmagiskboot.so" => {
                        flags.insert("Root / Magisk Utility".to_string());
                        notable_libs.insert(lib_file.to_string());
                    }
                    _ => {
                        if lib_file.starts_with("libcocos") {
                            engines.insert("Cocos2d".to_string());
                            notable_libs.insert(lib_file.to_string());
                        } else if lib_file.contains("artemis") || lib_file.contains("kirikiri") {
                            engines.insert("KiriKiri / Artemis (VN)".to_string());
                            notable_libs.insert(lib_file.to_string());
                        }
                    }
                }
            }
        }

        if name.starts_with("META-INF/androidx.compose.")
            || name.starts_with("androidx/compose/")
        {
            engines.insert("Jetpack Compose".to_string());
        } else if name == "assets/index.android.bundle" {
            engines.insert("React Native".to_string());
        } else if name.starts_with("assets/flutter_assets/") {
            engines.insert("Flutter".to_string());
        } else if name.starts_with("assets/bin/Data/") {
            engines.insert("Unity".to_string());
        } else if name.starts_with("assets/x-renpy/") || name.starts_with("assets/renpy/") {
            engines.insert("Ren'Py".to_string());
        } else if name.ends_with("x-script_version.txt") || name.ends_with("script_version.txt") {
            has_renpy_script_ver = true;
            engines.insert("Ren'Py".to_string());
        } else if name.contains("bytecode-27.rpyb") {
            engines.insert("Ren'Py".to_string());
            if renpy_version.is_none() {
                renpy_version = Some("7 (Python 2.7)".to_string());
            }
        } else if name.contains("bytecode-3") && name.contains(".rpyb") {
            engines.insert("Ren'Py".to_string());
            if renpy_version.is_none() {
                renpy_version = Some("8 (Python 3)".to_string());
            }
        } else if name.starts_with("assets/") && name.ends_with(".pck") {
            engines.insert("Godot".to_string());
            godot_pck_paths.push(name.to_string());
        } else if name.starts_with("assets/.import/") {
            engines.insert("Godot".to_string());
            godot_major = Some(3);
        } else if name.starts_with("assets/.godot/") {
            engines.insert("Godot".to_string());
            godot_major = Some(4);
        } else if name == "assets/project.binary" {
            engines.insert("Godot".to_string());
            godot_has_project_binary = true;
        } else if name == "assets/_cl_" {
            engines.insert("Godot".to_string());
        } else if name.starts_with("assets/") && name.ends_with(".love") {
            engines.insert("LÖVE2D".to_string());
            love_paths.push(name.to_string());
        } else if name.starts_with("assets/") && name.ends_with(".droid") {
            engines.insert("GameMaker".to_string());
        } else if name == "assets/resource.car" {
            engines.insert("Solar2D (Corona)".to_string());
        } else if name == "assets/mmf.dat" {
            engines.insert("Clickteam Fusion".to_string());
        } else if name == "META-INF/AIR/application.xml" {
            engines.insert("Adobe AIR".to_string());
        } else if name.starts_with("META-INF/")
            && (name.ends_with(".RSA") || name.ends_with(".DSA") || name.ends_with(".EC"))
        {
            signer_entry = Some(name.to_string());
        } else if name.ends_with(".xp3") {
            engines.insert("KiriKiri / Artemis (VN)".to_string());
        } else if name.contains("play-services") || name.contains("com.google.android.gms") {
            flags.insert("Google Play Services".to_string());
        } else if name.contains("firebase") {
            flags.insert("Firebase".to_string());
        } else if name.contains("integrity") || name.contains("safetynet") {
            flags.insert("Play Integrity / SafetyNet".to_string());
        }
    }

    // Refine Godot major version from .pck GDPC header if not already known from .import/.godot
    if godot_major.is_none() {
        if let Some(pck) = godot_pck_paths.first() {
            if let Ok(mut e) = archive.by_name(pck) {
                let mut hdr = [0u8; 8];
                if e.read_exact(&mut hdr).is_ok() && &hdr[0..4] == b"GDPC" {
                    let fmt = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]);
                    godot_major = if fmt >= 2 { Some(4) } else { Some(3) };
                }
            }
        }
    }

    // Refine Ren'Py exact version from script_version.txt (e.g. "(7, 6, 2)")
    if has_renpy_script_ver {
        for cand in ["assets/x-game/x-script_version.txt", "assets/game/script_version.txt"] {
            if let Ok(mut e) = archive.by_name(cand) {
                let mut txt = String::new();
                if e.read_to_string(&mut txt).is_ok() {
                    let nums: Vec<&str> = txt
                        .trim()
                        .trim_matches(|c| c == '(' || c == ')')
                        .split(',')
                        .map(|s| s.trim())
                        .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
                        .collect();
                    if !nums.is_empty() {
                        let major = nums[0];
                        let ver = nums.join(".");
                        let py = if major == "7" || major == "6" {
                            "Python 2.7"
                        } else {
                            "Python 3"
                        };
                        renpy_version = Some(format!("{ver} ({py})"));
                    }
                    break;
                }
            }
        }
    }

    if let Some(ref table) = arsc_table {
        let arsc_layouts = table.layout_files().len();
        if arsc_layouts > layout_xml_count {
            layout_xml_count = arsc_layouts;
        }
    }

    if layout_xml_count > 0 {
        engines.insert("Android XML Views".to_string());
    }

    // Check manifest permissions/features for sensitive flags.
    for perm in &manifest.permissions {
        if perm.contains("BIND_DEVICE_ADMIN") || perm.contains("REQUEST_INSTALL_PACKAGES") {
            flags.insert("System / Privileged Permission".to_string());
        }
        if perm.contains("USE_BIOMETRIC") || perm.contains("USE_FINGERPRINT") {
            flags.insert("Biometrics".to_string());
        }
        if perm.contains("NFC") {
            flags.insert("NFC".to_string());
        }
        if perm.contains("INTERNET") {
            flags.insert("Network (INTERNET)".to_string());
        }
        if perm.contains("CAMERA") {
            flags.insert("Camera".to_string());
        }
    }
    for feat in &manifest.features {
        if feat.contains("vulkan") {
            flags.insert("Vulkan".to_string());
        }
    }

    let abi_vec: Vec<String> = abis.into_iter().collect();
    let has_x86 = abi_vec.iter().any(|a| a == "x86_64" || a == "x86");
    let arm_only = !abi_vec.is_empty() && !has_x86;
        let heavy_engine = engines.iter().any(|e| {
        matches!(
            e.as_str(),
            "Unity"
                | "Unreal Engine"
                | "Godot"
                | "Flutter"
                | "React Native"
                | "Ren'Py"
                | "GameMaker"
                | "Cocos2d"
                | "Defold"
                | "LÖVE2D"
                | "LibGDX"
                | "KiriKiri / Artemis (VN)"
                | "Xamarin / .NET MAUI"
                | "RPG Maker (EasyRPG/MKXP)"
                | "Adobe AIR"
                | "Solar2D (Corona)"
                | "SDL2 Native"
                | "Clickteam Fusion"
                | "MonoGame / FNA"
        )
    });
    let has_compose = engines.contains("Jetpack Compose");
    let has_webview = engines.contains("WebView / Hybrid (HTML5)");
    let has_play_integrity = flags.contains("Play Integrity / SafetyNet");
    let has_root_tool = flags.contains("Root / Magisk Utility");

    // Compatibility decision logic
    let mut reasons = Vec::new();
    let mut warnings = Vec::new();

    if has_root_tool {
        warnings.push("APK appears to be an Android root/system tool; meaningful only on Android OS.".to_string());
    }
    if flags.contains("Google Play Services") {
        warnings.push("Uses Google Play Services (not included in zero-bloat Tier 1 runtime).".to_string());
    }
    if flags.contains("Firebase") {
        warnings.push("Uses Firebase SDK (analytics/push/auth calls may fail or need stubbing).".to_string());
    }
    if arm_only {
        warnings.push(format!(
            "Native libraries are ARM-only ({}); requires translation or Tier 2 fallback.",
            abi_vec.join(", ")
        ));
    }
    if manifest.min_sdk.unwrap_or(0) >= 31 {
        warnings.push(format!(
            "Targets newer Android baseline (minSdk {}); may rely on newer APIs.",
            manifest.min_sdk.unwrap_or(0)
        ));
    }

    let (tier, estimated_ram_mb) = if has_play_integrity || has_root_tool {
        if has_play_integrity {
            reasons.push("References Play Integrity / SafetyNet attestation, which cannot pass on a desktop runtime.".to_string());
        } else {
            reasons.push("Android-kernel/system tool (not a standalone desktop app).".to_string());
        }
        (CompatTier::D, "N/A".to_string())
    } else if (engines.contains("Unity") || engines.contains("Unreal Engine") || engines.contains("Godot"))
        && arm_only
    {
        reasons.push("Heavy 3D/game engine packaged as ARM-only native code; impractical on dual-core 4 GB i3-4005U.".to_string());
        (CompatTier::D, "N/A".to_string())
    } else if has_webview && (!heavy_engine || engines.iter().any(|e| e.contains("HTML5"))) && so_count <= 2 && !has_compose {
        reasons.push(format!(
            "Contains {} web assets (HTML/JS); ideal for Tier 1 + built-in Edge WebView2 host.",
            web_asset_count
        ));
        (CompatTier::B, "120–180 MB".to_string())
    } else if !heavy_engine && !has_compose && so_count == 0 {
        reasons.push(format!(
            "Pure DEX ({} dex file(s)) with {} XML layout(s) and zero native .so libraries.",
            dex_count, layout_xml_count
        ));
        (CompatTier::A, "40–100 MB".to_string())
    } else if !heavy_engine && !has_compose && so_count <= 4 && !arm_only {
        reasons.push("Small Android XML Views APK with x86 native support.".to_string());
        (CompatTier::A, "50–120 MB".to_string())
    } else {
        let mut detail = Vec::new();
        if has_compose {
            detail.push("Jetpack Compose");
        }
        if heavy_engine {
            detail.push("non-XML runtime/game engine");
        }
        if so_count > 0 {
            detail.push("native .so libraries");
        }
        reasons.push(format!(
            "Uses {}; recommended for optional Tier 2 zero-WSL MicroVM fallback.",
            detail.join(", ")
        ));
        (CompatTier::C, "512–768 MB (0 MB idle)".to_string())
    };

    Ok(ApkReport {
        file_path: path_ref.display().to_string(),
        file_size_bytes,
        total_entries,
        manifest,
        dex: DexInfo {
            count: dex_count,
            total_bytes: dex_bytes,
        },
        native: NativeInfo {
            abis: abi_vec,
            so_count,
            total_so_bytes,
            notable_libs: notable_libs.into_iter().collect(),
        },
        layout_xml_count,
        web_asset_count,
        has_resources_arsc,
        detected_engines: engines.into_iter().collect(),
        detected_flags: flags.into_iter().collect(),
        renpy_version,
        unity_backend,
        godot_major,
        godot_has_project_binary,
        godot_pck_paths,
        love_paths,
        bundle_format: bundle_format.to_string(),
        split_apk_count,
        obb_count,
        signer_info: signer_entry.map(|s| {
            let mut buf = Vec::new();
            if let Ok(mut e) = archive.by_name(&s) {
                if e.read_to_end(&mut buf).is_ok() && !buf.is_empty() {
                    let fp = sha256_hex(&buf);
                    return format!("v1 ({s}) sha256:{}", &fp[..16]);
                }
            }
            format!("v1 ({s})")
        }),
        tier,
        tier_label: tier.label().to_string(),
        estimated_ram_mb,
        reasons,
        warnings,
    })
}
