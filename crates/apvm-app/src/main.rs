#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use apvm_apk::{inspect_apk, parse_arsc, parse_axml, ApkReport, CompatTier, ResourceTable};
use apvm_dex::DexFile;
use apvm_fw::AndroidFramework;
use apvm_sandbox::{
    app_dir, append_log, create_desktop_shortcut, dir_size_bytes, export_app_backup,
    import_app_backup, install_apk, install_package_with_progress, installed_apk_path, list_apps,
    load_cached_report, load_config, load_meta, open_data_folder, portable_data_root,
    read_log_tail, remove_app, remove_app_keep_saves, save_config, set_allow_internet,
    set_apk_file_association, AppConfig,
};
use apvm_ui::{
    count_nodes, extract_web_assets, inflate_layout, launch_webview_app, run_library_gui,
    run_native_window, show_alert, show_confirm_dialog, LibraryCallbacks, LibraryEntry, UiPrefs,
};
use apvm_vm::{DalvikVm, ObjKind, Value};
use apvm_vmhost::{
    apply_process_memory_limit_mb, enable_whpx_elevated, install_android_iso_with_progress,
    install_android_lite_iso, install_engine, install_engine_with_progress,
    install_qemu_portable, install_qemu_with_progress, launch_godot_pack, launch_godot_project,
    launch_love_game, launch_microvm, launch_renpy_game, list_active_apvm_processes,
    marker_is_fresh, portable_engines_root, portable_vm_root, probe_engines, probe_host,
    write_marker, ANDROID_ISO_SIZE_MB, GODOT3_SIZE_MB, GODOT4_SIZE_MB, LOVE2D_SIZE_MB,
    QEMU_SIZE_MB, RENPY7_SIZE_MB, RENPY8_SIZE_MB,
};
use std::env;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::sync::Arc;
use std::time::Instant;
use zip::ZipArchive;

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Re-attaches to the caller's terminal only if stdout isn't already piped/redirected.
#[cfg(all(windows, not(debug_assertions)))]
fn attach_parent_console() {
    use std::ffi::c_void;
    extern "system" {
        fn AttachConsole(dw_process_id: u32) -> i32;
        fn GetStdHandle(n_std_handle: u32) -> *mut c_void;
    }
    const STD_OUTPUT_HANDLE: u32 = 0xFFFF_FFF5;
    const ATTACH_PARENT_PROCESS: u32 = 0xFFFF_FFFF;
    unsafe {
        let h = GetStdHandle(STD_OUTPUT_HANDLE);
        if h.is_null() || h == (-1isize as *mut c_void) {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

#[cfg(not(all(windows, not(debug_assertions))))]
fn attach_parent_console() {}

fn fmt_bytes(b: u64) -> String {
    if b >= 1024 * 1024 {
        format!("{:.2} MB", b as f64 / (1024.0 * 1024.0))
    } else if b >= 1024 {
        format!("{:.1} KB", b as f64 / 1024.0)
    } else {
        format!("{b} B")
    }
}

fn find_flag_value<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    let pos = args.iter().position(|a| a == flag)?;
    args.get(pos + 1).map(|s| s.as_str())
}

/// Shared APK bundle helper — eliminates duplicated ZIP/ARSC/DEX loading across commands.
struct ApkBundle {
    path: PathBuf,
    report: ApkReport,
    archive: ZipArchive<File>,
    arsc: Option<ResourceTable>,
}

impl ApkBundle {
    fn open(path: impl AsRef<Path>) -> Result<Self, String> {
        let p = path.as_ref().to_path_buf();
        let file = File::open(&p).map_err(|e| format!("open failed: {e}"))?;
        let file_len = file.metadata().map(|m| m.len()).unwrap_or(0);
        // Use cached inspect.json when opening an already-installed app.apk
        let cached = p
            .parent()
            .and_then(|d| {
                let txt = fs::read_to_string(d.join("inspect.json")).ok()?;
                serde_json::from_str::<ApkReport>(&txt).ok()
            })
            .filter(|r| r.file_size_bytes == file_len || p.file_name().and_then(|s| s.to_str()) == Some("app.apk"));
        let report = match cached {
            Some(r) => r,
            None => inspect_apk(&p).map_err(|e| format!("inspect failed: {e}"))?,
        };
        let mut archive = ZipArchive::new(file).map_err(|e| format!("zip failed: {e}"))?;
        let arsc = archive.by_name("resources.arsc").ok().and_then(|mut e| {
            let mut buf = Vec::with_capacity(e.size() as usize);
            e.read_to_end(&mut buf).ok()?;
            parse_arsc(&buf).ok()
        });
        Ok(Self {
            path: p,
            report,
            archive,
            arsc,
        })
    }

    fn title(&self) -> String {
        self.report
            .manifest
            .app_label
            .clone()
            .unwrap_or_else(|| self.report.manifest.package.clone())
    }

    fn launcher_desc(&self) -> Option<String> {
        let a = self.report.manifest.launcher_activity.as_deref()?;
        let full = if a.starts_with('.') {
            format!("{}{a}", self.report.manifest.package)
        } else {
            a.to_string()
        };
        Some(format!("L{};", full.replace('.', "/")))
    }

    fn dex_names(&mut self) -> Vec<String> {
        let mut names: Vec<String> = (0..self.archive.len())
            .filter_map(|i| {
                let name = self.archive.by_index_raw(i).ok()?.name().to_string();
                if name.ends_with(".dex") && !name.contains('/') {
                    Some(name)
                } else {
                    None
                }
            })
            .collect();
        names.sort();
        names
    }

    fn load_dexes(&mut self) -> Vec<DexFile> {
        let names = self.dex_names();
        let mut out = Vec::with_capacity(names.len());
        for dname in names {
            let mut raw = Vec::new();
            if let Ok(mut e) = self.archive.by_name(&dname) {
                if e.read_to_end(&mut raw).is_ok() {
                    if let Ok(d) = DexFile::parse(raw) {
                        out.push(d);
                    }
                }
            }
        }
        out
    }

    fn resolve_layout(&mut self, preferred: Option<&str>, res_id: Option<u32>) -> Option<(String, String)> {
        if let Some(req) = preferred {
            if let Some(hit) = self.arsc.as_ref().and_then(|t| {
                t.layout_files()
                    .into_iter()
                    .find(|(n, _)| n == req || n.contains(req))
            }) {
                return Some(hit);
            }
            let p = format!("res/layout/{req}.xml");
            if self.archive.by_name(&p).is_ok() {
                return Some((req.to_string(), p));
            }
            return None;
        }
        if let Some(rid) = res_id {
            if let Some(hit) = self.arsc.as_ref().and_then(|t| {
                let entry = t.entries.get(&rid)?;
                let path = t.resolve_string(rid)?;
                Some((entry.name.clone(), path))
            }) {
                return Some(hit);
            }
        }
        self.arsc.as_ref().and_then(|t| {
            let layouts = t.layout_files();
            layouts
                .iter()
                .find(|(n, _)| n == "activity_main")
                .or_else(|| layouts.iter().find(|(n, _)| n.contains("main")))
                .or_else(|| layouts.first())
                .cloned()
        })
    }

    fn read_entry(&mut self, name: &str) -> Result<Vec<u8>, String> {
        let mut buf = Vec::new();
        self.archive
            .by_name(name)
            .map_err(|e| e.to_string())?
            .read_to_end(&mut buf)
            .map_err(|e| e.to_string())?;
        Ok(buf)
    }

    fn open_layout(&mut self, preferred: Option<&str>, res_id: Option<u32>) -> Result<(), String> {
        let (lname, lpath) = self
            .resolve_layout(preferred, res_id)
            .ok_or_else(|| "no suitable XML layout found in APK".to_string())?;
        let buf = self.read_entry(&lpath)?;
        let xml = parse_axml(&buf).map_err(|e| e.to_string())?;
        let root = inflate_layout(&xml, self.arsc.as_ref());
        let n = count_nodes(&root);
        let status = format!(
            "APVM Tier 1  •  {}  •  layout={lname} ({n} views)",
            self.report.manifest.package
        );
        let title = self.title();
        run_native_window(&title, &status, root)
    }
}

fn print_help() {
    println!(
        "APVM v{VERSION} — Ultra-light zero-WSL Android APK runner for Windows

USAGE:
    apvm                                  Launch modern dark Win32 Library GUI (no console window)
    apvm gui                              Same as running apvm with no arguments
    apvm install <file.apk>               Install APK into portable sandbox + export .ico icon
    apvm list                             List all installed apps
    apvm run <file.apk | package>         Launch app [--heap-mb <N>] [--microvm]
    apvm vm-status                        Probe optional Tier 2 WHPX / QEMU MicroVM readiness
    apvm vm-enable-whpx                   Check VT-x/OS and enable HypervisorPlatform (NO WSL)
    apvm vm-setup [--qemu] [--android]    Download portable QEMU and/or Android-x86 Lite ISO
    apvm engines                          Show portable Ren'Py 7/8 & Godot 4 runner status
    apvm engine-setup <name>              Download renpy7 ({RENPY7_SIZE_MB} MB), renpy8 ({RENPY8_SIZE_MB} MB), or godot4 ({GODOT4_SIZE_MB} MB)
    apvm shortcut <package>               Create a Windows Desktop shortcut (.lnk)
    apvm remove <package>                 Uninstall app and delete its sandbox folder
    apvm inspect <file.apk> [--json]      Analyze manifest, ABIs, engines, and Tier A-D verdict
    apvm dump <file.apk> [options]        Decode manifest, ARSC, layouts, icon, or DEX bytecode
    apvm preview <file.apk> [options]     Preview decoded XML layout or HTML5 assets (--web)
    apvm extract-renpy <file.apk>         Extract Ren'Py assets/x-game/ to sandbox for PC SDK
    apvm run-headless <file.apk>          Run Activity.onCreate inside Tier 1 Dalvik VM
    apvm --help | --version

DUMP OPTIONS:
    --layout <name>   --dex <Class[#method]>   --extract-icon <out.png>"
    );
}

fn run_inspect(args: &[String]) {
    if args.is_empty() {
        eprintln!("Error: missing APK path.\nUsage: apvm inspect <file.apk> [--json]");
        process::exit(2);
    }
    let apk_path = &args[0];
    let as_json = args.iter().skip(1).any(|a| a == "--json");
    let start = Instant::now();
    let report = match inspect_apk(apk_path) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("Error inspecting '{apk_path}': {e}");
            process::exit(1);
        }
    };
    let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&report).unwrap_or_default());
        return;
    }
    println!("============================================================");
    println!("APVM Pre-Flight Report ({elapsed_ms:.1} ms)");
    println!("============================================================");
    println!("File:       {} ({})", report.file_path, fmt_bytes(report.file_size_bytes));
    if let Some(ref label) = report.manifest.app_label {
        println!("App Label:  {label}");
    }
    println!("Package:    {}", report.manifest.package);
    println!(
        "Version:    {} (code: {})",
        report.manifest.version_name.as_deref().unwrap_or("-"),
        report.manifest.version_code.map(|c| c.to_string()).unwrap_or_else(|| "-".into())
    );
    println!(
        "SDK:        minSdk={}  targetSdk={}",
        report.manifest.min_sdk.map(|s| s.to_string()).unwrap_or_else(|| "-".into()),
        report.manifest.target_sdk.map(|s| s.to_string()).unwrap_or_else(|| "-".into())
    );
    println!("Launcher:   {}", report.manifest.launcher_activity.as_deref().unwrap_or("(none)"));
    if let Some(ref ic) = report.manifest.app_icon_path {
        println!("Icon:       {ic}");
    }
    println!(
        "Components: {} act, {} svc, {} rcv, {} prv | {} perms",
        report.manifest.activity_count,
        report.manifest.service_count,
        report.manifest.receiver_count,
        report.manifest.provider_count,
        report.manifest.permissions.len()
    );
    println!("DEX:        {} file(s), {}", report.dex.count, fmt_bytes(report.dex.total_bytes));
    println!(
        "Resources:  arsc={} | layouts={} | web_assets={} | entries={}",
        report.has_resources_arsc, report.layout_xml_count, report.web_asset_count, report.total_entries
    );
    println!(
        "Native:     {} .so ({}) | ABIs: {}",
        report.native.so_count,
        fmt_bytes(report.native.total_so_bytes),
        if report.native.abis.is_empty() {
            "none (pure managed)".into()
        } else {
            report.native.abis.join(", ")
        }
    );
    if !report.detected_engines.is_empty() {
        println!("Engines:    {}", report.detected_engines.join(", "));
    }
    if let Some(ref rv) = report.renpy_version {
        println!("Ren'Py Ver: {rv}");
    }
    if let Some(ref ub) = report.unity_backend {
        println!("Unity Mode: {ub}");
    }
    if !report.godot_pck_paths.is_empty() {
        println!("Godot PCK:  {}", report.godot_pck_paths.join(", "));
    }
    if !report.detected_flags.is_empty() {
        println!("Flags:      {}", report.detected_flags.join(", "));
    }
    println!("------------------------------------------------------------");
    println!("Verdict:    {}", report.tier_label);
    println!("Est. RAM:   {}", report.estimated_ram_mb);
    for r in &report.reasons {
        println!("Reason:     {r}");
    }
    for w in &report.warnings {
        println!("Warning:    {w}");
    }
    println!("============================================================");
}

fn run_dump(args: &[String]) {
    if args.is_empty() {
        eprintln!("Usage: apvm dump <file.apk> [--layout <name>] [--dex <Class[#method]>] [--extract-icon <out.png>]");
        process::exit(2);
    }
    let mut bundle = match ApkBundle::open(&args[0]) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("Error: {e}");
            process::exit(1);
        }
    };
    let layout_req = find_flag_value(&args[1..], "--layout");
    let dex_req = find_flag_value(&args[1..], "--dex");
    let icon_out = find_flag_value(&args[1..], "--extract-icon");

    if let Some(out_path) = icon_out {
        match bundle.report.manifest.app_icon_path.clone() {
            Some(ic_path) => match bundle.read_entry(&ic_path) {
                Ok(buf) => {
                    if let Err(e) = fs::write(out_path, &buf) {
                        eprintln!("Write error: {e}");
                        process::exit(1);
                    }
                    println!("Extracted icon '{ic_path}' -> '{out_path}' ({} bytes)", buf.len());
                }
                Err(e) => {
                    eprintln!("Extract error: {e}");
                    process::exit(1);
                }
            },
            None => {
                eprintln!("No launcher icon resolved in resources.arsc");
                process::exit(1);
            }
        }
        if layout_req.is_none() && dex_req.is_none() {
            return;
        }
    }

    if let Some(lname) = layout_req {
        match bundle.resolve_layout(Some(lname), None) {
            Some((_, p)) => match bundle.read_entry(&p).and_then(|b| parse_axml(&b).map_err(|e| e.to_string())) {
                Ok(xml) => {
                    println!("<!-- {p} -->");
                    print!("{}", xml.to_pretty_xml(bundle.arsc.as_ref(), 0));
                }
                Err(e) => {
                    eprintln!("Failed to decode '{p}': {e}");
                    process::exit(1);
                }
            },
            None => {
                eprintln!("Layout '{lname}' not found in APK.");
                process::exit(1);
            }
        }
        if dex_req.is_none() {
            return;
        }
    }

    if let Some(target) = dex_req {
        let (class_filter, method_filter) = match target.split_once('#') {
            Some((c, m)) => (c, Some(m)),
            None => (target, None),
        };
        let dexes = bundle.load_dexes();
        let mut matched = false;
        for (idx, dex) in dexes.iter().enumerate() {
            let dname = format!("classes{}.dex", if idx == 0 { String::new() } else { (idx + 1).to_string() });
            for cls in &dex.classes {
                if !cls.descriptor.contains(class_filter) {
                    continue;
                }
                matched = true;
                println!("=== [{dname}] {} extends {} ===", cls.descriptor, cls.superclass.as_deref().unwrap_or("-"));
                for (is_virt, m) in dex.class_methods(cls) {
                    let Some(mref) = dex.methods.get(m.method_idx as usize) else {
                        continue;
                    };
                    if let Some(mf) = method_filter {
                        if !mref.name.contains(mf) {
                            continue;
                        }
                    }
                    let kind = if is_virt { "virtual" } else { "direct" };
                    println!("\nmethod [{kind}] {}{} (flags=0x{:x})", mref.name, mref.proto, m.access_flags);
                    if let Some(code) = dex.method_code(&m) {
                        println!("  regs={} ins={} outs={} tries={} insns={}", code.registers_size, code.ins_size, code.outs_size, code.tries_size, code.insns.len());
                        for line in dex.disassemble(&code) {
                            println!("{line}");
                        }
                    } else {
                        println!("  (abstract / native)");
                    }
                }
            }
        }
        if !matched {
            eprintln!("No class matching '{class_filter}' found.");
            process::exit(1);
        }
        return;
    }

    if let Ok(mbytes) = bundle.read_entry("AndroidManifest.xml") {
        if let Ok(xml) = parse_axml(&mbytes) {
            println!("=== Decoded AndroidManifest.xml ===");
            print!("{}", xml.to_pretty_xml(bundle.arsc.as_ref(), 0));
        }
    }
    if let Some(ref table) = bundle.arsc {
        println!("\n=== resources.arsc (pkg='{}', {} scalar entries) ===", table.package_name, table.entries.len());
        for (t, c) in table.type_counts() {
            println!("  {t:<16} {c}");
        }
        let layouts = table.layout_files();
        if !layouts.is_empty() {
            println!("\n=== Layouts (first 15 of {}) ===", layouts.len());
            for (n, p) in layouts.iter().take(15) {
                println!("  {n:<36} -> {p}");
            }
        }
    }
    let names = bundle.dex_names();
    println!("\n=== DEX Files ({}) ===", names.len());
    for dname in names {
        match bundle.read_entry(&dname).and_then(|r| DexFile::parse(r).map_err(|e| e.to_string())) {
            Ok(d) => println!(
                "  {dname}: dex {} | {} strings | {} types | {} fields | {} methods | {} classes",
                d.header.version, d.strings.len(), d.types.len(), d.fields.len(), d.methods.len(), d.classes.len()
            ),
            Err(e) => println!("  {dname}: parse error: {e}"),
        }
    }
}

fn run_headless(args: &[String]) {
    if args.is_empty() {
        eprintln!("Usage: apvm run-headless <file.apk> [--heap-mb <N>]");
        process::exit(2);
    }
    let heap_mb: usize = find_flag_value(&args[1..], "--heap-mb")
        .and_then(|s| s.parse().ok())
        .unwrap_or(64);
    let mut bundle = match ApkBundle::open(&args[0]) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("Error: {e}");
            process::exit(1);
        }
    };
    let Some(class_desc) = bundle.launcher_desc() else {
        eprintln!("No launcher Activity found in manifest.");
        process::exit(1);
    };
    let dexes = bundle.load_dexes();
    let sandbox = portable_data_root().join("apps").join(&bundle.report.manifest.package);
    let mut fw = AndroidFramework::new(bundle.report.manifest.package.clone(), sandbox, bundle.arsc);
    let mut vm = DalvikVm::new(dexes, heap_mb);
    let act = match vm.alloc_obj(&class_desc, ObjKind::Plain) {
        Ok(id) => id,
        Err(e) => {
            eprintln!("Alloc failed: {e}");
            process::exit(1);
        }
    };

    println!("Running {class_desc}->onCreate(null) [heap cap: {heap_mb} MB]");
    let start = Instant::now();
    let res = vm.invoke(&mut fw, &class_desc, "onCreate", "(Landroid/os/Bundle;)V", false, true, vec![Value::Obj(act), Value::Null]);
    println!("Elapsed:      {:.2} ms", start.elapsed().as_secs_f64() * 1000.0);
    println!("Dalvik heap:  {:.1} KB / {} MB ({} objects)", vm.heap_used_bytes() as f64 / 1024.0, heap_mb, vm.object_count());
    println!("ContentView:  {:?}", fw.content_view_res_id.map(|x| format!("0x{x:08x}")));
    for l in &fw.logs {
        println!("Log/{} {}: {}", l.level, l.tag, l.message);
    }
    for t in &fw.toasts {
        println!("Toast: {t}");
    }
    match res {
        Ok(_) => println!("Result:       OK (onCreate returned cleanly)"),
        Err(e) => println!("Result:       STOPPED ({e})"),
    }
}

fn extract_renpy_assets(bundle: &mut ApkBundle, game_dest: &Path) -> Result<(usize, u64), String> {
    let mut count = 0usize;
    let mut total_bytes = 0u64;
    for i in 0..bundle.archive.len() {
        let Ok(mut entry) = bundle.archive.by_index(i) else {
            continue;
        };
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_string();
        let Some(rest) = name.strip_prefix("assets/x-game/") else {
            continue;
        };
        // Strip Ren'Py Android `x-` prefix on every path segment & guard zip-slip
        let clean: Vec<String> = rest
            .replace('\\', "/")
            .split('/')
            .filter(|s| !s.is_empty() && *s != "." && *s != "..")
            .map(|seg| seg.strip_prefix("x-").unwrap_or(seg).to_string())
            .collect();
        if clean.is_empty() {
            continue;
        }
        let out_path = game_dest.join(clean.join("/"));
        if let Some(parent) = out_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(mut f) = File::create(&out_path) {
            if let Ok(n) = io::copy(&mut entry, &mut f) {
                count += 1;
                total_bytes += n;
            }
        }
    }
    Ok((count, total_bytes))
}

fn renpy_major_from_report(report: &ApkReport) -> u8 {
    if let Some(ref rv) = report.renpy_version {
        if rv.starts_with('8') || rv.contains("Python 3") {
            return 8;
        }
    }
    7
}

fn run_extract_renpy(args: &[String]) {
    if args.is_empty() {
        eprintln!("Usage: apvm extract-renpy <file.apk>");
        process::exit(2);
    }
    let mut bundle = match ApkBundle::open(&args[0]) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("Error: {e}");
            process::exit(1);
        }
    };
    let dest_root = portable_data_root()
        .join("apps")
        .join(&bundle.report.manifest.package)
        .join("renpy_project")
        .join("game");
    let (count, total_bytes) = match extract_renpy_assets(&mut bundle, &dest_root) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("Extract error: {e}");
            process::exit(1);
        }
    };
    if count == 0 {
        eprintln!("No Ren'Py assets/x-game/ entries found in '{}'.", args[0]);
        process::exit(1);
    }
    write_marker(&dest_root.join(".apvm_extracted"), bundle.report.file_size_bytes);
    let major = renpy_major_from_report(&bundle.report);
    println!(
        "Extracted {count} Ren'Py game files ({}) -> {}\nTip: Run 'apvm engine-setup renpy{major}' once, then launch directly with 'apvm run {}'!",
        fmt_bytes(total_bytes),
        dest_root.display(),
        bundle.report.manifest.package
    );
}

fn run_preview(args: &[String]) {
    if args.is_empty() {
        eprintln!("Usage: apvm preview <file.apk> [--layout <name>] [--web]");
        process::exit(2);
    }
    let mut bundle = match ApkBundle::open(&args[0]) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("Error: {e}");
            process::exit(1);
        }
    };
    let layout_req = find_flag_value(&args[1..], "--layout");
    let force_web = args.iter().skip(1).any(|a| a == "--web");

    if force_web {
        let sandbox = portable_data_root().join("apps").join(&bundle.report.manifest.package);
        match extract_web_assets(&bundle.path, &sandbox) {
            Ok(Some(index)) => match launch_webview_app(&index, &sandbox) {
                Ok(msg) => println!("{msg}"),
                Err(e) => {
                    eprintln!("WebView error: {e}");
                    process::exit(1);
                }
            },
            Ok(None) => {
                eprintln!("No HTML/Web assets found under assets/ in this APK.");
                process::exit(1);
            }
            Err(e) => {
                eprintln!("Asset extraction error: {e}");
                process::exit(1);
            }
        }
        return;
    }

    if let Err(e) = bundle.open_layout(layout_req, None) {
        eprintln!("Preview failed: {e}");
        process::exit(1);
    }
}

fn run_app(args: &[String], from_gui_shortcut: bool) {
    if args.is_empty() {
        eprintln!("Usage: apvm run <file.apk | package> [--heap-mb <N>] [--microvm]");
        process::exit(2);
    }
    let data_root = portable_data_root();
    let target = &args[0];
    let resolved_path = if Path::new(target).exists() {
        PathBuf::from(target)
    } else if let Some(p) = installed_apk_path(&data_root, target) {
        p
    } else {
        let msg = format!("'{target}' is neither an existing APK file nor an installed package.");
        if from_gui_shortcut {
            show_alert("APVM Launch Error", &msg, true);
        } else {
            eprintln!("Error: {msg}");
        }
        process::exit(1);
    };

    let heap_mb: usize = find_flag_value(&args[1..], "--heap-mb")
        .and_then(|s| s.parse().ok())
        .unwrap_or(64);
    let force_microvm = args.iter().skip(1).any(|a| a == "--microvm");

    let mut bundle = match ApkBundle::open(&resolved_path) {
        Ok(b) => b,
        Err(e) => {
            if from_gui_shortcut {
                show_alert("APVM Launch Error", &e, true);
            } else {
                eprintln!("Error: {e}");
            }
            process::exit(1);
        }
    };
    let title = bundle.title();

    if force_microvm {
        let vm_root = portable_vm_root();
        match launch_microvm(&vm_root, &title) {
            Ok(msg) => {
                println!("{msg}");
                return;
            }
            Err(e) => {
                if from_gui_shortcut {
                    show_alert("Tier 2 MicroVM Unavailable", &e, true);
                } else {
                    eprintln!("Tier 2 MicroVM unavailable: {e}");
                }
                process::exit(1);
            }
        }
    }

    let sandbox = data_root.join("apps").join(&bundle.report.manifest.package);
    let allow_net = load_meta(&data_root, &bundle.report.manifest.package)
        .map(|m| m.allow_internet)
        .unwrap_or(true);

    // Hybrid HTML5 / WebView / RPG Maker / Construct APKs -> isolated Edge app window
    if bundle.report.tier == CompatTier::B || bundle.report.web_asset_count > 0 {
        if let Ok(Some(index)) = extract_web_assets(&bundle.path, &sandbox) {
            match launch_webview_app(&index, &sandbox) {
                Ok(msg) => {
                    append_log(&data_root, &format!("LAUNCH web {}: {msg}", bundle.report.manifest.package));
                    println!("{msg}");
                    return;
                }
                Err(e) => eprintln!("WebView warning: {e}"),
            }
        }
    }

    // Visual Novel (Ren'Py) native Windows PC bridge — zero WSL, zero Android VM!
    if bundle.report.detected_engines.iter().any(|e| e == "Ren'Py") {
        let major = renpy_major_from_report(&bundle.report);
        let engines_root = portable_engines_root();
        let proj_dir = sandbox.join("renpy_project");
        let game_dir = proj_dir.join("game");
        let marker = game_dir.join(".apvm_extracted");
        if !marker_is_fresh(&marker, bundle.report.file_size_bytes) {
            if let Ok((n, _)) = extract_renpy_assets(&mut bundle, &game_dir) {
                if n > 0 {
                    write_marker(&marker, bundle.report.file_size_bytes);
                }
            }
        }
        match launch_renpy_game(&engines_root, &proj_dir, major) {
            Ok(msg) => {
                append_log(&data_root, &format!("LAUNCH renpy{major} {}: {msg}", bundle.report.manifest.package));
                println!("{msg}");
                return;
            }
            Err(e) => {
                let msg = format!(
                    "{title} is a Ren'Py {} Visual Novel.\nIts game assets are ready in:\n{}\n\n{e}",
                    bundle.report.renpy_version.as_deref().unwrap_or("7/8"),
                    game_dir.display()
                );
                if from_gui_shortcut {
                    if show_confirm_dialog(
                        &format!("Download Ren'Py {major} SDK?"),
                        &format!("{msg}\n\nDownload official portable Ren'Py {major} SDK (~157 MB) into engines\\ now?"),
                    ) {
                        let _ = Command::new("powershell")
                            .args([
                                "-NoProfile",
                                "-Command",
                                &format!(
                                    "& '{}' engine-setup renpy{major}; Pause",
                                    std::env::current_exe().unwrap_or_default().display()
                                ),
                            ])
                            .spawn();
                    }
                } else {
                    eprintln!("{msg}");
                }
                process::exit(1);
            }
        }
    }

    // Godot native Windows PC bridge (.pck or unpacked project.binary) — zero WSL, zero Android VM!
    if bundle.report.detected_engines.iter().any(|e| e == "Godot") {
        let major = bundle.report.godot_major.unwrap_or(4);
        if !bundle.report.godot_pck_paths.is_empty() {
            let pck_entry = bundle.report.godot_pck_paths[0].clone();
            let pck_out = sandbox.join("godot_pack").join("game.pck");
            if !pck_out.exists() {
                if let Ok(bytes) = bundle.read_entry(&pck_entry) {
                    if let Some(parent) = pck_out.parent() {
                        let _ = fs::create_dir_all(parent);
                    }
                    let _ = fs::write(&pck_out, bytes);
                }
            }
            match launch_godot_pack(&portable_engines_root(), &pck_out, major) {
                Ok(msg) => {
                    append_log(&data_root, &format!("LAUNCH godot{major} {}: {msg}", bundle.report.manifest.package));
                    println!("{msg}");
                    return;
                }
                Err(e) => {
                    let msg = format!("{title} is a Godot {major} game (extracted game.pck).\n\n{e}");
                    if from_gui_shortcut {
                        show_alert("Godot Runner Needed", &msg, true);
                    } else {
                        eprintln!("{msg}");
                    }
                    process::exit(1);
                }
            }
        } else if bundle.report.godot_has_project_binary {
            let proj_dir = sandbox.join("godot_project");
            if !proj_dir.join("project.binary").exists() {
                let _ = fs::create_dir_all(&proj_dir);
                for i in 0..bundle.archive.len() {
                    if let Ok(mut entry) = bundle.archive.by_index(i) {
                        if entry.is_dir() {
                            continue;
                        }
                        let name = entry.name().to_string();
                        if let Some(rel) = name.strip_prefix("assets/") {
                            let clean: Vec<&str> = rel
                                .split('/')
                                .filter(|s| !s.is_empty() && *s != "." && *s != "..")
                                .collect();
                            if !clean.is_empty() {
                                let out_p = proj_dir.join(clean.join("/"));
                                if let Some(par) = out_p.parent() {
                                    let _ = fs::create_dir_all(par);
                                }
                                if let Ok(mut f) = File::create(&out_p) {
                                    let _ = io::copy(&mut entry, &mut f);
                                }
                            }
                        }
                    }
                }
            }
            match launch_godot_project(&portable_engines_root(), &proj_dir, major) {
                Ok(msg) => {
                    append_log(&data_root, &format!("LAUNCH godot{major} {}: {msg}", bundle.report.manifest.package));
                    println!("{msg}");
                    return;
                }
                Err(e) => {
                    let msg = format!("{title} is a Godot {major} game.\n\n{e}");
                    if from_gui_shortcut {
                        show_alert("Godot Runner Needed", &msg, true);
                    } else {
                        eprintln!("{msg}");
                    }
                    process::exit(1);
                }
            }
        }
    }

    // LÖVE2D native Windows PC bridge (.love) — zero WSL, zero Android VM!
    if bundle.report.detected_engines.iter().any(|e| e == "LÖVE2D")
        && !bundle.report.love_paths.is_empty()
    {
        let love_entry = bundle.report.love_paths[0].clone();
        let love_out = sandbox.join("love_game").join("game.love");
        if !love_out.exists() {
            if let Ok(bytes) = bundle.read_entry(&love_entry) {
                if let Some(parent) = love_out.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                let _ = fs::write(&love_out, bytes);
            }
        }
        match launch_love_game(&portable_engines_root(), &love_out) {
            Ok(msg) => {
                append_log(&data_root, &format!("LAUNCH love2d {}: {msg}", bundle.report.manifest.package));
                println!("{msg}");
                return;
            }
            Err(e) => {
                let msg = format!("{title} is a LÖVE2D game.\n\n{e}");
                if from_gui_shortcut {
                    show_alert("LÖVE2D Runner Needed", &msg, true);
                } else {
                    eprintln!("{msg}");
                }
                process::exit(1);
            }
        }
    }

    // Honest early dialog for Tier C/D engine APKs (Unity ARM, Flutter, Play Integrity)
    if matches!(bundle.report.tier, CompatTier::C | CompatTier::D) {
        let engines = if bundle.report.detected_engines.is_empty() {
            "native/system".to_string()
        } else {
            bundle.report.detected_engines.join(", ")
        };
        let unity_note = bundle
            .report
            .unity_backend
            .as_ref()
            .map(|b| format!("\nUnity Backend: {b}"))
            .unwrap_or_default();
        let extra = if bundle.report.tier == CompatTier::C {
            "\n\nTip: Click 'WHPX / VM' to stage optional Tier 2 (QEMU + Android-x86 Lite ISO), then launch with '--microvm'."
        } else if bundle.report.detected_engines.iter().any(|e| e == "Unity") {
            "\n\nTip: ARM-only Unity games require Android-x86_64 with ARM translation (libhoudini) inside Tier 2 QEMU/WHPX."
        } else {
            ""
        };
        let msg = format!(
            "{title} ({})\nVerdict: {}\nEngines: {engines}{unity_note}\nABIs: {}\n\n{}{extra}",
            bundle.report.manifest.package,
            bundle.report.tier_label,
            if bundle.report.native.abis.is_empty() { "none".into() } else { bundle.report.native.abis.join(", ") },
            bundle.report.reasons.join("\n")
        );
        if from_gui_shortcut {
            show_alert(&format!("Cannot run {title} in Tier 1"), &msg, true);
        } else {
            eprintln!("{msg}");
        }
        process::exit(1);
    }

    // Tier A: run onCreate headlessly to capture setContentView resource ID, then show native Win32 UI
    let mut content_res_id: Option<u32> = None;
    if let Some(class_desc) = bundle.launcher_desc() {
        let dexes = bundle.load_dexes();
        let mut fw = AndroidFramework::new(bundle.report.manifest.package.clone(), sandbox, bundle.arsc.clone());
        fw.allow_internet = allow_net;
        let mut vm = DalvikVm::new(dexes, heap_mb);
        if let Ok(act) = vm.alloc_obj(&class_desc, ObjKind::Plain) {
            let _ = vm.invoke(&mut fw, &class_desc, "onCreate", "(Landroid/os/Bundle;)V", false, true, vec![Value::Obj(act), Value::Null]);
            content_res_id = fw.content_view_res_id;
        }
    }

    if let Err(e) = bundle.open_layout(None, content_res_id) {
        if from_gui_shortcut {
            show_alert(&format!("Could not open {title}"), &e, true);
        } else {
            eprintln!("Could not open native window: {e}");
        }
        process::exit(1);
    }
}

fn format_vm_status() -> String {
    let st = probe_host(&portable_vm_root());
    let mut s = String::new();
    s.push_str("============================================================\n");
    s.push_str("APVM Tier 2 MicroVM Host Status (Zero WSL)\n");
    s.push_str("============================================================\n");
    s.push_str(&format!("Windows Build:      {} (WHPX supported: {})\n", st.os_build, if st.os_supports_whpx { "YES" } else { "NO" }));
    s.push_str(&format!("CPU VT-x / AMD-V:   {}\n", match st.cpu_virt_supported { Some(true) => "ENABLED in firmware", Some(false) => "DISABLED in BIOS / unsupported", None => "Unknown" }));
    s.push_str(&format!("WinHvPlatform.dll:  {}\n", if st.whpx_dll_present { "Present" } else { "Missing" }));
    s.push_str(&format!("WHPX Hypervisor:    {}\n", if st.whpx_hypervisor_present { "ENABLED (Active)" } else { "Not enabled yet" }));
    s.push_str(&format!(
        "AEHD / HAXM Driver: AEHD={} | HAXM={}\n",
        if st.aehd_driver_present { "Running" } else { "Not installed" },
        if st.hax_driver_present { "Running" } else { "Not installed" }
    ));
    s.push_str(&format!(
        "QEMU Accels:        {}\n",
        if st.qemu_accels.is_empty() { "Unknown".to_string() } else { st.qemu_accels.join(", ") }
    ));
    s.push_str(&format!(
        "Selected Accel:     {}{}\n",
        st.selected_accel.label(),
        if st.selected_accel.is_hardware() { " (Hardware Accelerated)" } else { " (Software Fallback)" }
    ));
    s.push_str(&format!("Host RAM:           {} MB total | {} MB free\n", st.total_ram_mb, st.avail_ram_mb));
    s.push_str(&format!("Safe Guest Cap:     {} MB (0 MB when closed)\n", st.recommended_guest_ram_mb));
    s.push_str(&format!("Portable QEMU:      {}\n", st.qemu_path.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "Not staged".into())));
    s.push_str(&format!("Guest QCOW2 Disk:   {}\n", st.guest_image_path.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "Not staged".into())));
    s.push_str(&format!("Android Lite ISO:   {}\n", st.guest_iso_path.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "Not staged".into())));
    s.push_str(&format!("Ready to launch:    {}\n", if st.ready_to_launch { "YES" } else { "NO (Tier 1 & PC Engine bridges active)" }));
    for n in &st.notes {
        s.push_str(&format!("Note:               {n}\n"));
    }
    s.push_str("============================================================");
    s
}

fn run_vm_status() {
    println!("{}", format_vm_status());
}

fn run_vm_enable_whpx() {
    match enable_whpx_elevated() {
        Ok(msg) => println!("{msg}"),
        Err(e) => {
            eprintln!("WHPX Error: {e}");
            process::exit(1);
        }
    }
}

fn run_vm_setup(args: &[String]) {
    let all = args.is_empty() || args.iter().any(|a| a == "--all");
    let want_qemu = all || args.iter().any(|a| a == "--qemu");
    let want_android = all || args.iter().any(|a| a == "--android");
    let vm_root = portable_vm_root();

    if want_qemu {
        println!("Downloading official QEMU w64 (~{QEMU_SIZE_MB} MB) -> {}", vm_root.join("qemu").display());
        match install_qemu_portable(&vm_root, true) {
            Ok(p) => println!("QEMU staged: {}", p.display()),
            Err(e) => {
                eprintln!("QEMU setup error: {e}");
                process::exit(1);
            }
        }
    }
    if want_android {
        println!("Downloading official Android-x86 9.0-r2 x86_64 ISO (~{ANDROID_ISO_SIZE_MB} MB) -> {}", vm_root.join("images").display());
        match install_android_lite_iso(&vm_root, true) {
            Ok(p) => println!("Android Lite ISO staged: {}", p.display()),
            Err(e) => {
                eprintln!("Android ISO setup error: {e}");
                process::exit(1);
            }
        }
    }
}

fn format_engines_status() -> String {
    let root = portable_engines_root();
    let es = probe_engines(&root);
    format!(
        "Portable PC Game Engine Bridges (Zero WSL / Zero VM)\n\
         Root: {}\n\n\
         • Ren'Py 7 SDK (Python 2.7 VNs, ~{RENPY7_SIZE_MB} MB): {}\n\
         • Ren'Py 8 SDK (Python 3 VNs, ~{RENPY8_SIZE_MB} MB):   {}\n\
         • Godot 3 Windows (~{GODOT3_SIZE_MB} MB):             {}\n\
         • Godot 4 Windows (~{GODOT4_SIZE_MB} MB):             {}\n\
         • LÖVE2D 11.5 Windows (~{LOVE2D_SIZE_MB} MB):         {}\n\n\
         Install via terminal:\n\
           apvm engine-setup <renpy7 | renpy8 | godot3 | godot4 | love2d | all>",
        root.display(),
        es.renpy7_exe.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "Not installed".into()),
        es.renpy8_exe.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "Not installed".into()),
        es.godot3_exe.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "Not installed".into()),
        es.godot4_exe.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "Not installed".into()),
        es.love2d_exe.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "Not installed".into()),
    )
}

fn run_engine_setup(args: &[String]) {
    let Some(kind) = args.first() else {
        eprintln!("Usage: apvm engine-setup <renpy7 | renpy8 | godot3 | godot4 | love2d | all>");
        process::exit(2);
    };
    let root = portable_engines_root();
    if kind == "all" {
        for k in ["renpy7", "renpy8", "godot3", "godot4", "love2d"] {
            println!("Installing portable engine '{k}' into {} ...", root.display());
            match install_engine(&root, k, true) {
                Ok(exe) => println!("Ready! {k}: {}", exe.display()),
                Err(e) => eprintln!("Engine '{k}' setup error: {e}"),
            }
        }
        return;
    }
    println!("Installing portable engine '{kind}' into {} ...", root.display());
    match install_engine(&root, kind, true) {
        Ok(exe) => println!("Ready! Engine executable: {}", exe.display()),
        Err(e) => {
            eprintln!("Engine setup error: {e}");
            process::exit(1);
        }
    }
}

fn prefs_to_cfg(p: &UiPrefs) -> AppConfig {
    AppConfig {
        first_run_done: p.first_run_done,
        easy_mode: p.easy_mode,
        theme: p.theme.clone(),
        download_policy: p.download_policy.clone(),
        default_heap_mb: p.default_heap_mb,
        default_allow_internet: p.default_allow_internet,
        verbose_mode: p.verbose_mode,
    }
}

fn cfg_to_prefs(c: &AppConfig) -> UiPrefs {
    UiPrefs {
        first_run_done: c.first_run_done,
        easy_mode: c.easy_mode,
        theme: c.theme.clone(),
        download_policy: c.download_policy.clone(),
        default_heap_mb: c.default_heap_mb,
        default_allow_internet: c.default_allow_internet,
        verbose_mode: c.verbose_mode,
    }
}

fn required_engine_for_report(r: &ApkReport) -> Option<&'static str> {
    if r.detected_engines.iter().any(|e| e == "Ren'Py") {
        let major = renpy_major_from_report(r);
        return Some(if major <= 7 { "renpy7" } else { "renpy8" });
    }
    if r.detected_engines.iter().any(|e| e == "Godot")
        && (!r.godot_pck_paths.is_empty() || r.godot_has_project_binary)
    {
        return Some(if r.godot_major == Some(3) { "godot3" } else { "godot4" });
    }
    if r.detected_engines.iter().any(|e| e == "LÖVE2D") && !r.love_paths.is_empty() {
        return Some("love2d");
    }
    None
}

fn engine_installed(kind: &str) -> bool {
    let es = probe_engines(&portable_engines_root());
    match kind {
        "renpy7" => es.renpy7_exe.is_some(),
        "renpy8" => es.renpy8_exe.is_some(),
        "godot3" => es.godot3_exe.is_some(),
        "godot4" => es.godot4_exe.is_some(),
        "love2d" => es.love2d_exe.is_some(),
        _ => true,
    }
}

fn run_gui() {
    let data_root = portable_data_root();
    let exe_path = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("apvm.exe"));

    let dr_prefs_l = data_root.clone();
    let dr_prefs_s = data_root.clone();
    let dr_list = data_root.clone();
    let dr_inst = data_root.clone();
    let dr_launch = data_root.clone();
    let dr_info = data_root.clone();
    let dr_sc = data_root.clone();
    let dr_data = data_root.clone();
    let dr_net = data_root.clone();
    let dr_bak = data_root.clone();
    let dr_rm = data_root.clone();
    let dr_eng = data_root.clone();
    let dr_vm = data_root.clone();
    let dr_log = data_root.clone();
    let exe_launch = exe_path.clone();
    let exe_assoc = exe_path.clone();

    let cbs = LibraryCallbacks {
        load_prefs: Box::new(move || cfg_to_prefs(&load_config(&dr_prefs_l))),
        save_prefs: Box::new(move |p| {
            let _ = save_config(&dr_prefs_s, &prefs_to_cfg(p));
        }),
        list: Box::new(move || {
            list_apps(&dr_list)
                .into_iter()
                .map(|m| {
                    let ic = app_dir(&dr_list, &m.package)
                        .ok()
                        .map(|d| d.join("icon.ico"))
                        .filter(|p| p.exists())
                        .map(|p| p.display().to_string());
                    let eng = if m.primary_engine.is_empty() {
                        "Android".to_string()
                    } else {
                        m.primary_engine.clone()
                    };
                    let blob = format!(
                        "{} {} {} tier {} {}",
                        m.label, m.package, eng, m.tier, m.version_name
                    )
                    .to_ascii_lowercase();
                    let easy_status = match m.tier.as_str() {
                        "A" => "Ready to Play (Native Android)",
                        "B" => "Ready to Play (Web / HTML5)",
                        "C" if eng.starts_with("Ren'Py") || eng.starts_with("Godot") || eng == "LÖVE2D" => {
                            "PC Game Bridge Ready"
                        }
                        "C" => "Needs Tier 2 MicroVM",
                        _ => "Limited / Unsupported on this PC",
                    };
                    LibraryEntry {
                        package: m.package.clone(),
                        tier: m.tier.clone(),
                        display: format!("{}  (v{})", m.label, m.version_name),
                        detail: format!(
                            "{eng}  •  {}  •  {}  •  {}  •  Est. {}",
                            m.package,
                            fmt_bytes(m.apk_size_bytes),
                            if m.allow_internet { "Net: ON" } else { "Offline" },
                            m.estimated_ram_mb
                        ),
                        easy_detail: format!(
                            "{easy_status}  •  {eng}  •  {}",
                            fmt_bytes(m.apk_size_bytes)
                        ),
                        icon_path: ic,
                        search_blob: blob,
                    }
                })
                .collect()
        }),
        install: Arc::new(move |apk_path, prog| {
            let meta = install_package_with_progress(&dr_inst, Path::new(apk_path), |pct, msg| {
                prog.progress(pct, msg);
            })?;
            append_log(
                &dr_inst,
                &format!("INSTALL {} ({}) Tier {}", meta.package, meta.primary_engine, meta.tier),
            );
            Ok(format!(
                "Installed '{}' ({}) [Tier {} • {}]{}",
                meta.label,
                meta.package,
                meta.tier,
                meta.primary_engine,
                if meta.has_icon { " + icon.ico" } else { "" }
            ))
        }),
        launch: Arc::new(move |pkg, prog| {
            prog.progress(15, &format!("Checking requirements for '{pkg}'..."));
            if let Some(report) = load_cached_report(&dr_launch, pkg) {
                if let Some(req_eng) = required_engine_for_report(&report) {
                    if !engine_installed(req_eng) {
                        let cfg = load_config(&dr_launch);
                        let should_dl = cfg.download_policy == "all"
                            || show_confirm_dialog(
                                "Dependency Required",
                                &format!(
                                    "'{}' requires the portable '{req_eng}' runner.\n\nDownload it now into engines\\ with live progress?",
                                    report.manifest.app_label.as_deref().unwrap_or(pkg)
                                ),
                            );
                        if should_dl {
                            prog.log(&format!("Downloading required dependency: {req_eng}..."));
                            install_engine_with_progress(&portable_engines_root(), req_eng, |pct, msg| {
                                prog.progress(pct, msg);
                            })?;
                            append_log(&dr_launch, &format!("ENGINE-SETUP {req_eng} (on-demand)"));
                        } else {
                            return Err(format!("Launch cancelled — '{req_eng}' not installed."));
                        }
                    }
                }
            }
            prog.progress(90, &format!("Launching '{pkg}'..."));
            let child = Command::new(&exe_launch)
                .args(["run", pkg, "--from-gui"])
                .spawn()
                .map_err(|e| format!("failed to launch '{pkg}': {e}"))?;
            let _ = apply_process_memory_limit_mb(child.id(), 512);
            prog.progress(100, &format!("Launched '{pkg}'."));
            Ok(format!("Launched '{pkg}'."))
        }),
        info: Box::new(move |pkg| {
            let r = match load_cached_report(&dr_info, pkg) {
                Some(cached) => cached,
                None => {
                    let apk = installed_apk_path(&dr_info, pkg)
                        .ok_or_else(|| format!("APK missing for '{pkg}'"))?;
                    inspect_apk(&apk).map_err(|e| e.to_string())?
                }
            };
            let sb_bytes = app_dir(&dr_info, pkg).map(|d| dir_size_bytes(&d)).unwrap_or(0);
            let mut out = format!(
                "Label:      {}\nPackage:    {}\nFormat:     {} (splits: {}, OBBs: {})\nVersion:    {} (code {})\nSDK:        min={}  target={}\nVerdict:    {}\nEst. RAM:   {}\nEngines:    {}\nABIs:       {}\nSandbox:    {}\n",
                r.manifest.app_label.as_deref().unwrap_or(&r.manifest.package),
                r.manifest.package,
                if r.bundle_format.is_empty() { "APK" } else { &r.bundle_format },
                r.split_apk_count,
                r.obb_count,
                r.manifest.version_name.as_deref().unwrap_or("-"),
                r.manifest.version_code.unwrap_or(0),
                r.manifest.min_sdk.map(|x| x.to_string()).unwrap_or_else(|| "-".into()),
                r.manifest.target_sdk.map(|x| x.to_string()).unwrap_or_else(|| "-".into()),
                r.tier_label,
                r.estimated_ram_mb,
                if r.detected_engines.is_empty() { "none".into() } else { r.detected_engines.join(", ") },
                if r.native.abis.is_empty() { "none (pure managed)".into() } else { r.native.abis.join(", ") },
                fmt_bytes(sb_bytes),
            );
            if let Some(ref sig) = r.signer_info {
                out.push_str(&format!("Signer:     {sig}\n"));
            }
            if let Some(ref rv) = r.renpy_version {
                out.push_str(&format!("Ren'Py Ver: {rv}\n"));
            }
            if let Some(ref ub) = r.unity_backend {
                out.push_str(&format!("Unity Mode: {ub}\n"));
            }
            if !r.warnings.is_empty() {
                out.push_str("\nWarnings:\n");
                for w in &r.warnings {
                    out.push_str(&format!("• {w}\n"));
                }
            }
            if !r.reasons.is_empty() {
                out.push_str("\nNotes:\n");
                for reason in &r.reasons {
                    out.push_str(&format!("• {reason}\n"));
                }
            }
            Ok(out)
        }),
        shortcut: Box::new(move |pkg| {
            let lnk = create_desktop_shortcut(&dr_sc, pkg, &exe_path)?;
            Ok(format!("Shortcut created: {}", lnk.display()))
        }),
        open_data: Box::new(move |pkg| {
            open_data_folder(&dr_data, pkg)?;
            Ok(format!("Opened sandbox folder for '{pkg}'."))
        }),
        toggle_net: Box::new(move |pkg| {
            let cur = load_meta(&dr_net, pkg)?;
            let updated = set_allow_internet(&dr_net, pkg, !cur.allow_internet)?;
            Ok(format!(
                "{} network: {}",
                updated.label,
                if updated.allow_internet { "ON" } else { "OFFLINE" }
            ))
        }),
        backup: Box::new(move |pkg, dest| {
            let n = export_app_backup(&dr_bak, pkg, Path::new(dest))?;
            Ok(format!("Exported {n} sandbox file(s) to {dest}"))
        }),
        remove: Box::new(move |pkg, keep_saves| {
            if keep_saves {
                let saved = remove_app_keep_saves(&dr_rm, pkg)?;
                append_log(&dr_rm, &format!("REMOVE {pkg} (kept saves -> {})", saved.display()));
                Ok(format!("Removed '{pkg}' (saves & settings kept in {}).", saved.display()))
            } else {
                remove_app(&dr_rm, pkg)?;
                append_log(&dr_rm, &format!("REMOVE {pkg} (deleted all)"));
                Ok(format!("Removed '{pkg}' and all sandbox data."))
            }
        }),
        engines: Arc::new(move |download_all, prog| {
            let root = portable_engines_root();
            let all_keys = ["renpy7", "renpy8", "godot3", "godot4", "love2d"];
            if download_all {
                let total = all_keys.len() as u32;
                for (idx, k) in all_keys.iter().enumerate() {
                    if engine_installed(k) {
                        prog.log(&format!("Skipping {k} (already installed)."));
                        continue;
                    }
                    let base = (idx as u32 * 100) / total;
                    install_engine_with_progress(&root, k, |pct, msg| {
                        let overall = base + (pct / total);
                        prog.progress(overall.min(99), &format!("[{k}] {msg}"));
                    })?;
                    append_log(&dr_eng, &format!("ENGINE-SETUP {k}"));
                }
                prog.progress(100, "All portable game engines installed!");
                return Ok("All portable game engines installed!".to_string());
            }

            let status = format_engines_status();
            let missing: Vec<&str> = all_keys.into_iter().filter(|k| !engine_installed(k)).collect();
            if missing.is_empty() {
                show_alert("Portable Game Engines", &status, false);
                return Ok("All portable game engines are installed.".to_string());
            }
            if show_confirm_dialog(
                "Portable Game Engines",
                &format!(
                    "{status}\n\nMissing engine(s): {}\n\nDownload missing portable engines now (with live progress bar)?",
                    missing.join(", ")
                ),
            ) {
                let total = missing.len() as u32;
                for (idx, k) in missing.iter().enumerate() {
                    let base = (idx as u32 * 100) / total;
                    install_engine_with_progress(&root, k, |pct, msg| {
                        let overall = base + (pct / total);
                        prog.progress(overall.min(99), &format!("[{k}] {msg}"));
                    })?;
                    append_log(&dr_eng, &format!("ENGINE-SETUP {k}"));
                }
                prog.progress(100, "Missing engines downloaded!");
                Ok("Downloaded missing portable engines.".to_string())
            } else {
                Ok("Checked portable game engines.".to_string())
            }
        }),
        vm_whpx: Arc::new(move |prog| {
            prog.progress(10, "Probing Windows Hypervisor Platform & VT-x...");
            let vm_root = portable_vm_root();
            let status_txt = format_vm_status();
            let st = probe_host(&vm_root);
            if !st.selected_accel.is_hardware() {
                if show_confirm_dialog(
                    "Tier 2 WHPX & MicroVM",
                    &format!("{status_txt}\n\nEnable Windows Hypervisor Platform (HypervisorPlatform ONLY — NO WSL) now?"),
                ) {
                    let msg = enable_whpx_elevated()?;
                    append_log(&dr_vm, &format!("WHPX: {msg}"));
                    return Ok(msg);
                }
            } else if !st.ready_to_launch {
                if show_confirm_dialog(
                    "Tier 2 QEMU & Android Lite",
                    &format!("{status_txt}\n\nDownload official portable QEMU (~{QEMU_SIZE_MB} MB) + Android-x86 9.0-r2 Lite ISO (~{ANDROID_ISO_SIZE_MB} MB) now?"),
                ) {
                    install_qemu_with_progress(&vm_root, |pct, msg| {
                        prog.progress(pct / 2, &format!("[QEMU] {msg}"));
                    })?;
                    install_android_iso_with_progress(&vm_root, |pct, msg| {
                        prog.progress(50 + pct / 2, &format!("[Android ISO] {msg}"));
                    })?;
                    append_log(&dr_vm, "VM-SETUP qemu + android-lite completed");
                    return Ok("Portable QEMU + Android-x86 Lite ISO staged!".to_string());
                }
            } else {
                show_alert("Tier 2 WHPX & MicroVM", &status_txt, false);
            }
            Ok("Checked WHPX / Tier 2 MicroVM status.".to_string())
        }),
        view_log: Box::new(move || read_log_tail(&dr_log, 60)),
        set_file_assoc: Arc::new(move |enable| set_apk_file_association(enable, &exe_assoc)),
    };

    if let Err(e) = run_library_gui(cbs) {
        show_alert("APVM Error", &e, true);
        process::exit(1);
    }
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        run_gui();
        return;
    }
    if args[0] == "gui" {
        run_gui();
        return;
    }
    let from_gui = args.iter().any(|a| a == "--from-gui");
    if !from_gui {
        attach_parent_console();
    }

    if args[0] == "--help" || args[0] == "-h" || args[0] == "help" {
        print_help();
        return;
    }
    if args[0] == "--version" || args[0] == "-V" {
        println!("apvm {VERSION}");
        return;
    }

    let data_root = portable_data_root();
    match args[0].as_str() {
        "install" => {
            if args.len() < 2 {
                eprintln!("Usage: apvm install <file.apk>");
                process::exit(2);
            }
            match install_apk(&data_root, Path::new(&args[1])) {
                Ok(m) => println!(
                    "Installed '{}' ({} v{}) [Tier {}] | icon.ico={} | {}",
                    m.label,
                    m.package,
                    m.version_name,
                    m.tier,
                    m.has_icon,
                    data_root.join("apps").join(&m.package).display()
                ),
                Err(e) => {
                    eprintln!("Install error: {e}");
                    process::exit(1);
                }
            }
        }
        "list" => {
            let apps = list_apps(&data_root);
            if apps.is_empty() {
                println!("No apps installed in {}", data_root.join("apps").display());
            } else {
                for m in apps {
                    println!(
                        "[Tier {}] {:<24} {:<32} v{:<10} {:>8}  {}",
                        m.tier,
                        m.label,
                        m.package,
                        m.version_name,
                        fmt_bytes(m.apk_size_bytes),
                        if m.allow_internet { "Net:ON" } else { "OFFLINE" }
                    );
                }
            }
        }
        "shortcut" => {
            if args.len() < 2 {
                eprintln!("Usage: apvm shortcut <package>");
                process::exit(2);
            }
            let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("apvm.exe"));
            match create_desktop_shortcut(&data_root, &args[1], &exe) {
                Ok(lnk) => println!("Created shortcut: {}", lnk.display()),
                Err(e) => {
                    eprintln!("Shortcut error: {e}");
                    process::exit(1);
                }
            }
        }
        "remove" => {
            if args.len() < 2 {
                eprintln!("Usage: apvm remove <package> [--keep-saves]");
                process::exit(2);
            }
            let keep = args.iter().skip(2).any(|a| a == "--keep-saves");
            if keep {
                match remove_app_keep_saves(&data_root, &args[1]) {
                    Ok(saved) => println!("Removed '{}' (saves & settings kept in {}).", args[1], saved.display()),
                    Err(e) => {
                        eprintln!("Remove error: {e}");
                        process::exit(1);
                    }
                }
            } else {
                match remove_app(&data_root, &args[1]) {
                    Ok(()) => println!("Removed '{}'.", args[1]),
                    Err(e) => {
                        eprintln!("Remove error: {e}");
                        process::exit(1);
                    }
                }
            }
        }
        "restore" => {
            if args.len() < 3 {
                eprintln!("Usage: apvm restore <package> <backup.zip>");
                process::exit(2);
            }
            match import_app_backup(&data_root, &args[1], Path::new(&args[2])) {
                Ok(n) => println!("Restored {n} file(s) into '{}'.", args[1]),
                Err(e) => {
                    eprintln!("Restore error: {e}");
                    process::exit(1);
                }
            }
        }
        "ps" => {
            let procs = list_active_apvm_processes();
            if procs.is_empty() {
                println!("No active APVM / engine processes.");
            } else {
                for (pid, name, mb) in procs {
                    println!("PID {:<7} {:<24} {:.1} MB", pid, name, mb);
                }
            }
        }
        "inspect" => run_inspect(&args[1..]),
        "dump" => run_dump(&args[1..]),
        "extract-renpy" => run_extract_renpy(&args[1..]),
        "run-headless" => run_headless(&args[1..]),
        "preview" => run_preview(&args[1..]),
        "run" => run_app(&args[1..], from_gui),
        "vm-status" => run_vm_status(),
        "vm-enable-whpx" => run_vm_enable_whpx(),
        "vm-setup" => run_vm_setup(&args[1..]),
        "engines" => println!("{}", format_engines_status()),
        "engine-setup" => run_engine_setup(&args[1..]),
        other => {
            eprintln!("Unknown command '{other}'. Run 'apvm --help' for usage.");
            process::exit(2);
        }
    }
}
