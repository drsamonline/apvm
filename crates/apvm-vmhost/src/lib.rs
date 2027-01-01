//! Optional Tier 2 zero-WSL MicroVM controller (`apvm-vmhost`).
//!
//! Probes Windows native `WinHvPlatform.dll` (WHPX) without requiring Administrator
//! elevation, checks CPU virtualization firmware support, offers one-click elevated
//! WHPX enablement (zero WSL), locates/bootstraps portable QEMU + Android-x86 Lite ISO,
//! guards host RAM on 4 GB laptops, and provides native Ren'Py / Godot engine launchers.

pub mod engines;

pub use engines::{
    find_godot_exe, find_love_exe, find_renpy_exe, install_android_iso_with_progress,
    install_android_lite_iso, install_engine, install_engine_with_progress,
    install_qemu_portable, install_qemu_with_progress, launch_godot_pack, launch_godot_project,
    launch_love_game, launch_renpy_game, marker_is_fresh, portable_engines_root, probe_engines,
    write_marker, EngineStatus, ANDROID_ISO_SIZE_MB, GODOT3_SIZE_MB, GODOT4_SIZE_MB,
    LOVE2D_SIZE_MB, QEMU_SIZE_MB, RENPY7_SIZE_MB, RENPY8_SIZE_MB,
};

use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccelKind {
    Whpx,
    Aehd,
    Hax,
    Tcg,
}

impl AccelKind {
    pub fn label(self) -> &'static str {
        match self {
            AccelKind::Whpx => "WHPX",
            AccelKind::Aehd => "AEHD",
            AccelKind::Hax => "HAXM",
            AccelKind::Tcg => "TCG",
        }
    }

    pub fn is_hardware(self) -> bool {
        !matches!(self, AccelKind::Tcg)
    }

    pub fn qemu_accel_arg(self) -> &'static str {
        match self {
            AccelKind::Whpx => "whpx",
            AccelKind::Aehd => "aehd",
            AccelKind::Hax => "hax",
            AccelKind::Tcg => "tcg,thread=multi",
        }
    }
}

#[derive(Debug, Clone)]
pub struct HostVirtStatus {
    pub whpx_dll_present: bool,
    pub whpx_hypervisor_present: bool,
    pub aehd_driver_present: bool,
    pub hax_driver_present: bool,
    pub qemu_accels: Vec<String>,
    pub selected_accel: AccelKind,
    pub cpu_virt_supported: Option<bool>,
    pub os_build: u32,
    pub os_supports_whpx: bool,
    pub total_ram_mb: u64,
    pub avail_ram_mb: u64,
    pub recommended_guest_ram_mb: u64,
    pub qemu_path: Option<PathBuf>,
    pub guest_image_path: Option<PathBuf>,
    pub guest_iso_path: Option<PathBuf>,
    pub ready_to_launch: bool,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct MicroVmConfig {
    pub qemu_path: PathBuf,
    pub guest_image_path: Option<PathBuf>,
    pub guest_iso_path: Option<PathBuf>,
    pub ram_mb: u64,
    pub cpus: u32,
    pub accel: AccelKind,
    pub window_title: String,
    pub adb_forward_port: u16,
}

/// Safe guest RAM budget tuned to avoid starving Windows on low-RAM machines.
pub fn recommend_guest_ram_mb(total_ram_mb: u64) -> u64 {
    if total_ram_mb <= 4_500 {
        512
    } else if total_ram_mb <= 6_500 {
        768
    } else {
        1024
    }
}

/// Returns the portable `vm/` root adjacent to `apvm.exe` (falls back to cwd).
pub fn portable_vm_root() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
        .join("vm")
}

#[cfg(windows)]
fn query_memory_mb() -> (u64, u64) {
    #[repr(C)]
    struct MemoryStatusEx {
        dw_length: u32,
        dw_memory_load: u32,
        ull_total_phys: u64,
        ull_avail_phys: u64,
        ull_total_page_file: u64,
        ull_avail_page_file: u64,
        ull_total_virtual: u64,
        ull_avail_virtual: u64,
        ull_avail_extended_virtual: u64,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalMemoryStatusEx(buf: *mut MemoryStatusEx) -> i32;
    }
    unsafe {
        let mut ms = std::mem::zeroed::<MemoryStatusEx>();
        ms.dw_length = std::mem::size_of::<MemoryStatusEx>() as u32;
        if GlobalMemoryStatusEx(&mut ms) != 0 {
            (ms.ull_total_phys / (1024 * 1024), ms.ull_avail_phys / (1024 * 1024))
        } else {
            (0, 0)
        }
    }
}

#[cfg(not(windows))]
fn query_memory_mb() -> (u64, u64) {
    (0, 0)
}

#[cfg(windows)]
fn probe_whpx() -> (bool, bool) {
    use std::ffi::{c_void, CString};
    type GetCapFn = unsafe extern "system" fn(u32, *mut c_void, u32, *mut u32) -> i32;
    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryA(name: *const i8) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const i8) -> *mut c_void;
    }
    const WHV_CAP_HYPERVISOR_PRESENT: u32 = 0;

    unsafe {
        let dll = CString::new("WinHvPlatform.dll").unwrap();
        let lib = LoadLibraryA(dll.as_ptr());
        if lib.is_null() {
            return (false, false);
        }
        let sym = CString::new("WHvGetCapability").unwrap();
        let fp = GetProcAddress(lib, sym.as_ptr());
        if fp.is_null() {
            return (true, false);
        }
        let get_cap: GetCapFn = std::mem::transmute_copy(&fp);
        let mut present: i32 = 0;
        let mut written: u32 = 0;
        let hr = get_cap(
            WHV_CAP_HYPERVISOR_PRESENT,
            (&mut present as *mut i32) as *mut c_void,
            std::mem::size_of::<i32>() as u32,
            &mut written,
        );
        (true, hr == 0 && present != 0)
    }
}

#[cfg(not(windows))]
fn probe_whpx() -> (bool, bool) {
    (false, false)
}

#[cfg(windows)]
fn probe_kernel_service_running(service_name: &str) -> bool {
    let Ok(out) = Command::new("sc").args(["query", service_name]).output() else {
        return false;
    };
    if !out.status.success() {
        return false;
    }
    let txt = String::from_utf8_lossy(&out.stdout).to_ascii_uppercase();
    txt.contains("STATE") && txt.contains("RUNNING")
}

#[cfg(not(windows))]
fn probe_kernel_service_running(_service_name: &str) -> bool {
    false
}

/// Queries `qemu-system-x86_64.exe -accel help` for compiled-in accelerators.
pub fn probe_qemu_accels(qemu_path: &Path) -> Vec<String> {
    let Ok(out) = Command::new(qemu_path).args(["-accel", "help"]).output() else {
        return Vec::new();
    };
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    combined
        .lines()
        .map(|l| l.trim().to_ascii_lowercase())
        .filter(|l| !l.is_empty() && !l.starts_with("accelerators"))
        .collect()
}

/// Selects the fastest available accelerator: WHPX -> AEHD -> HAXM -> TCG.
pub fn select_accel(
    whpx_active: bool,
    aehd_active: bool,
    hax_active: bool,
    qemu_accels: &[String],
) -> AccelKind {
    let supports = |name: &str| qemu_accels.is_empty() || qemu_accels.iter().any(|a| a == name);
    if whpx_active && supports("whpx") {
        AccelKind::Whpx
    } else if aehd_active && supports("aehd") {
        AccelKind::Aehd
    } else if hax_active && supports("hax") {
        AccelKind::Hax
    } else {
        AccelKind::Tcg
    }
}

#[cfg(windows)]
fn probe_os_build() -> u32 {
    // Windows 10 1803 = build 17134 (minimum for Windows Hypervisor Platform / WHPX)
    let out = Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            "[System.Environment]::OSVersion.Version.Build",
        ])
        .output();
    out.ok()
        .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse::<u32>().ok())
        .unwrap_or(0)
}

#[cfg(not(windows))]
fn probe_os_build() -> u32 {
    0
}

#[cfg(windows)]
fn probe_cpu_virt_firmware() -> Option<bool> {
    let out = Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            "(Get-CimInstance Win32_Processor | Select-Object -First 1 -ExpandProperty VirtualizationFirmwareEnabled)",
        ])
        .output()
        .ok()?;
    let txt = String::from_utf8_lossy(&out.stdout).trim().to_ascii_lowercase();
    if txt == "true" {
        Some(true)
    } else if txt == "false" {
        Some(false)
    } else {
        None
    }
}

#[cfg(not(windows))]
fn probe_cpu_virt_firmware() -> Option<bool> {
    None
}

/// Checks OS build + CPU VT-x/AMD-V firmware support and triggers elevated WHPX enablement
/// (`HypervisorPlatform` ONLY — does NOT install or enable WSL).
pub fn enable_whpx_elevated() -> Result<String, String> {
    let status = probe_host(&portable_vm_root());
    if status.whpx_hypervisor_present {
        return Ok("Windows Hypervisor Platform (WHPX) is already enabled and active.".to_string());
    }
    if status.os_build > 0 && !status.os_supports_whpx {
        return Err(format!(
            "Unsupported Windows build ({}). Windows Hypervisor Platform requires Windows 10 1803 (build 17134) or newer.",
            status.os_build
        ));
    }
    if status.cpu_virt_supported == Some(false) {
        return Err(
            "Hardware virtualization (Intel VT-x / AMD-V) is disabled in BIOS/UEFI or unsupported by this CPU. \
             Restart PC, enter BIOS/UEFI, enable 'Virtualization Technology (VT-x / SVM)', then try again."
                .to_string(),
        );
    }

    #[cfg(windows)]
    {
        use std::ffi::c_void;
        use std::ptr;
        #[link(name = "shell32")]
        extern "system" {
            fn ShellExecuteW(
                hwnd: *mut c_void,
                op: *const u16,
                file: *const u16,
                params: *const u16,
                dir: *const u16,
                show: i32,
            ) -> isize;
        }
        fn wide(s: &str) -> Vec<u16> {
            s.encode_utf16().chain(std::iter::once(0)).collect()
        }
        let op = wide("runas");
        let file = wide("powershell.exe");
        let params = wide(
            "-NoProfile -ExecutionPolicy Bypass -Command \"Write-Host 'Enabling Windows Hypervisor Platform (NO WSL)...' -ForegroundColor Cyan; \
             Enable-WindowsOptionalFeature -Online -FeatureName HypervisorPlatform -All -NoRestart; \
             Write-Host ''; Write-Host 'Done! Please reboot Windows to activate WHPX acceleration.' -ForegroundColor Green; \
             Pause\"",
        );
        let rc = unsafe {
            ShellExecuteW(
                ptr::null_mut(),
                op.as_ptr(),
                file.as_ptr(),
                params.as_ptr(),
                ptr::null(),
                1,
            )
        };
        if rc <= 32 {
            return Err("Elevation cancelled or failed (UAC declined). WHPX was not modified.".to_string());
        }
        Ok(
            "Launched elevated PowerShell to enable HypervisorPlatform (NO WSL). \
             After it finishes, reboot Windows to activate hardware-accelerated Tier 2 MicroVM."
                .to_string(),
        )
    }
    #[cfg(not(windows))]
    {
        Err("WHPX enablement is Windows-only.".to_string())
    }
}

/// Optional Windows Job Object RAM hard cap for child processes on low-RAM laptops.
#[cfg(windows)]
pub fn apply_process_memory_limit_mb(pid: u32, max_mb: usize) -> bool {
    use std::ffi::c_void;
    use std::ptr;
    const JOB_OBJECT_LIMIT_PROCESS_MEMORY: u32 = 0x0000_0100;
    const JOB_OBJECT_EXTENDED_LIMIT_INFO_CLASS: i32 = 9;
    const PROCESS_SET_QUOTA: u32 = 0x0100;
    const PROCESS_TERMINATE: u32 = 0x0001;

    #[repr(C)]
    struct JobObjectBasicLimitInfo {
        per_process_user_time_limit: i64,
        per_job_user_time_limit: i64,
        limit_flags: u32,
        min_working_set_size: usize,
        max_working_set_size: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }
    #[repr(C)]
    struct IoCounters {
        vals: [u64; 6],
    }
    #[repr(C)]
    struct JobObjectExtendedLimitInfo {
        basic: JobObjectBasicLimitInfo,
        io: IoCounters,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory_used: usize,
        peak_job_memory_used: usize,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn CreateJobObjectW(attrs: *mut c_void, name: *const u16) -> *mut c_void;
        fn SetInformationJobObject(job: *mut c_void, class: i32, info: *const c_void, len: u32) -> i32;
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
        fn AssignProcessToJobObject(job: *mut c_void, proc_h: *mut c_void) -> i32;
        fn CloseHandle(h: *mut c_void) -> i32;
    }

    unsafe {
        let job = CreateJobObjectW(ptr::null_mut(), ptr::null());
        if job.is_null() {
            return false;
        }
        let mut info = std::mem::zeroed::<JobObjectExtendedLimitInfo>();
        info.basic.limit_flags = JOB_OBJECT_LIMIT_PROCESS_MEMORY;
        info.process_memory_limit = max_mb.max(64) * 1024 * 1024;
        let ok = SetInformationJobObject(
            job,
            JOB_OBJECT_EXTENDED_LIMIT_INFO_CLASS,
            (&info as *const JobObjectExtendedLimitInfo) as *const c_void,
            std::mem::size_of::<JobObjectExtendedLimitInfo>() as u32,
        ) != 0;
        let proc_h = OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid);
        let assigned = if ok && !proc_h.is_null() {
            AssignProcessToJobObject(job, proc_h) != 0
        } else {
            false
        };
        if !proc_h.is_null() {
            CloseHandle(proc_h);
        }
        // Keep handle leaked intentionally so the cap persists while the child lives,
        // or close if assignment failed.
        if !assigned {
            CloseHandle(job);
        }
        assigned
    }
}

#[cfg(not(windows))]
pub fn apply_process_memory_limit_mb(_pid: u32, _max_mb: usize) -> bool {
    false
}

fn find_qemu(vm_root: &Path) -> Option<PathBuf> {
    let portable = vm_root.join("qemu").join("qemu-system-x86_64.exe");
    if portable.exists() {
        return Some(portable);
    }
    let common = [
        r"C:\Program Files\qemu\qemu-system-x86_64.exe",
        r"G:\qemu\qemu-system-x86_64.exe",
    ];
    for c in common {
        let p = PathBuf::from(c);
        if p.exists() {
            return Some(p);
        }
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let cand = dir.join("qemu-system-x86_64.exe");
            if cand.exists() {
                return Some(cand);
            }
        }
    }
    None
}

fn find_guest_image(vm_root: &Path) -> Option<PathBuf> {
    let img_dir = vm_root.join("images");
    for name in [
        "android-lite-x86_64.qcow2",
        "android-lite-x86_64.img",
        "android-x86_64.qcow2",
        "android-x86_64.img",
    ] {
        let p = img_dir.join(name);
        if p.exists() {
            return Some(p);
        }
    }
    None
}

fn find_guest_iso(vm_root: &Path) -> Option<PathBuf> {
    let img_dir = vm_root.join("images");
    for name in [
        "android-x86_64-9.0-r2.iso",
        "android-lite-x86_64.iso",
        "bliss-os-x86_64.iso",
    ] {
        let p = img_dir.join(name);
        if p.exists() {
            return Some(p);
        }
    }
    None
}

/// Probes WHPX, AEHD/HAXM kernel drivers, CPU virtualization, OS build, host RAM,
/// portable QEMU, and guest image/ISO.
pub fn probe_host(vm_root: &Path) -> HostVirtStatus {
    let (whpx_dll_present, whpx_hypervisor_present) = probe_whpx();
    let aehd_driver_present = probe_kernel_service_running("aehd");
    let hax_driver_present = probe_kernel_service_running("intelhaxm");
    let os_build = probe_os_build();
    let os_supports_whpx = os_build == 0 || os_build >= 17134;
    let cpu_virt_supported = probe_cpu_virt_firmware();
    let (total_ram_mb, avail_ram_mb) = query_memory_mb();
    let recommended_guest_ram_mb = recommend_guest_ram_mb(total_ram_mb);
    let qemu_path = find_qemu(vm_root);
    let guest_image_path = find_guest_image(vm_root);
    let guest_iso_path = find_guest_iso(vm_root);
    let qemu_accels = qemu_path
        .as_deref()
        .map(probe_qemu_accels)
        .unwrap_or_default();
    let selected_accel = select_accel(
        whpx_hypervisor_present,
        aehd_driver_present,
        hax_driver_present,
        &qemu_accels,
    );

    let mut notes = Vec::new();
    if os_build > 0 && !os_supports_whpx {
        notes.push(format!("Windows build {os_build} is older than 1803 (17134); WHPX is unsupported."));
    }
    if cpu_virt_supported == Some(false) {
        notes.push("CPU VT-x / AMD-V is disabled in BIOS/UEFI. Enable it to accelerate Tier 2 MicroVM.".to_string());
    } else if !selected_accel.is_hardware() {
        notes.push(
            "No hardware hypervisor active (WHPX/AEHD/HAXM). Click 'WHPX / VM' or run 'apvm vm-enable-whpx' (NO WSL needed), or install AEHD/HAXM with an AEHD/HAXM-enabled QEMU."
                .to_string(),
        );
    }
    if (aehd_driver_present && !qemu_accels.iter().any(|a| a == "aehd"))
        || (hax_driver_present && !qemu_accels.iter().any(|a| a == "hax"))
    {
        notes.push(
            "AEHD/HAXM driver is running, but the staged QEMU binary does not list 'aehd'/'hax' in '-accel help'."
                .to_string(),
        );
    }
    if qemu_path.is_none() {
        notes.push(format!(
            "Portable QEMU not staged yet. Run 'apvm vm-setup --qemu' (~{QEMU_SIZE_MB} MB) -> {}",
            vm_root.join("qemu").display()
        ));
    }
    if guest_image_path.is_none() && guest_iso_path.is_none() {
        notes.push(format!(
            "No Android Lite image/ISO staged. Run 'apvm vm-setup --android' (~{ANDROID_ISO_SIZE_MB} MB) -> {}",
            vm_root.join("images").display()
        ));
    }
    if total_ram_mb > 0 && total_ram_mb <= 4_500 {
        notes.push(
            "4 GB host detected: Tier 2 is strictly capped at 512 MB guest RAM (1 app at a time, 0 MB when closed)."
                .to_string(),
        );
    }

    let ready_to_launch = qemu_path.is_some() && (guest_image_path.is_some() || guest_iso_path.is_some());
    HostVirtStatus {
        whpx_dll_present,
        whpx_hypervisor_present,
        aehd_driver_present,
        hax_driver_present,
        qemu_accels,
        selected_accel,
        cpu_virt_supported,
        os_build,
        os_supports_whpx,
        total_ram_mb,
        avail_ram_mb,
        recommended_guest_ram_mb,
        qemu_path,
        guest_image_path,
        guest_iso_path,
        ready_to_launch,
        notes,
    }
}

/// Builds the lean, auto-shutdown QEMU command-line arguments (zero WSL).
pub fn build_qemu_args(cfg: &MicroVmConfig) -> Vec<String> {
    let mut args = vec![
        "-name".to_string(),
        cfg.window_title.clone(),
        "-machine".to_string(),
        "q35".to_string(),
        "-m".to_string(),
        format!("{}M", cfg.ram_mb),
        "-smp".to_string(),
        cfg.cpus.max(1).to_string(),
        "-no-reboot".to_string(),
        "-device".to_string(),
        "virtio-vga".to_string(),
    ];

    if let Some(ref img) = cfg.guest_image_path {
        args.push("-drive".to_string());
        args.push(format!("file={},if=virtio,cache=writeback", img.display()));
    }
    if let Some(ref iso) = cfg.guest_iso_path {
        args.push("-cdrom".to_string());
        args.push(iso.display().to_string());
        if cfg.guest_image_path.is_none() {
            args.push("-boot".to_string());
            args.push("d".to_string());
        } else {
            args.push("-boot".to_string());
            args.push("order=cd,menu=on".to_string());
        }
    }

    args.extend([
        "-netdev".to_string(),
        format!(
            "user,id=apvmnet,hostfwd=tcp:127.0.0.1:{}-:5555",
            cfg.adb_forward_port
        ),
        "-device".to_string(),
        "virtio-net-pci,netdev=apvmnet".to_string(),
        "-usb".to_string(),
        "-device".to_string(),
        "usb-tablet".to_string(),
    ]);

    args.push("-accel".to_string());
    args.push(cfg.accel.qemu_accel_arg().to_string());
    if cfg.accel.is_hardware() {
        args.push("-cpu".to_string());
        args.push("host".to_string());
    }
    args
}

/// Safely launches the Tier 2 MicroVM if staged and host has enough free RAM headroom.
pub fn launch_microvm(vm_root: &Path, title: &str) -> Result<String, String> {
    let status = probe_host(vm_root);
    let qemu = status
        .qemu_path
        .ok_or_else(|| "Tier 2 portable QEMU not found under vm\\qemu\\. Run 'apvm vm-setup --qemu'.".to_string())?;
    if status.guest_image_path.is_none() && status.guest_iso_path.is_none() {
        return Err("Tier 2 Android Lite image/ISO not found under vm\\images\\. Run 'apvm vm-setup --android'.".to_string());
    }

    // Guard host Windows stability: leave at least 512 MB free RAM.
    let needed = status.recommended_guest_ram_mb + 512;
    if status.avail_ram_mb > 0 && status.avail_ram_mb < needed {
        return Err(format!(
            "Insufficient free RAM for Tier 2 MicroVM (available {} MB, need >= {} MB to keep Windows responsive).",
            status.avail_ram_mb, needed
        ));
    }

    let cfg = MicroVmConfig {
        qemu_path: qemu.clone(),
        guest_image_path: status.guest_image_path,
        guest_iso_path: status.guest_iso_path,
        ram_mb: status.recommended_guest_ram_mb,
        cpus: 2,
        accel: status.selected_accel,
        window_title: format!("APVM Tier 2 — {title}"),
        adb_forward_port: 5555,
    };
    let args = build_qemu_args(&cfg);
    Command::new(&qemu)
        .args(&args)
        .spawn()
        .map_err(|e| format!("failed to launch QEMU: {e}"))?;

    Ok(format!(
        "Launched Tier 2 MicroVM ({} MB, accel={}, ADB 127.0.0.1:5555)",
        cfg.ram_mb,
        cfg.accel.label()
    ))
}

/// Connects to Tier 2 MicroVM via `adb.exe` (if present under `vm/adb/` or PATH),
/// installs `apk_path`, and launches `pkg/activity`.
pub fn adb_install_and_launch(
    vm_root: &Path,
    adb_port: u16,
    apk_path: &Path,
    pkg: &str,
    activity: Option<&str>,
) -> Result<String, String> {
    let local_adb = vm_root.join("adb").join("adb.exe");
    let adb = if local_adb.is_file() {
        local_adb
    } else {
        PathBuf::from("adb.exe")
    };
    let target = format!("127.0.0.1:{adb_port}");
    let _ = Command::new(&adb).args(["connect", &target]).output();
    let inst = Command::new(&adb)
        .args(["-s", &target, "install", "-r", &apk_path.display().to_string()])
        .output()
        .map_err(|e| format!("adb.exe unavailable ({e}). Place platform-tools under vm\\adb\\."))?;
    if !inst.status.success() {
        return Err(format!(
            "adb install failed: {}",
            String::from_utf8_lossy(&inst.stderr).trim()
        ));
    }
    if let Some(act) = activity {
        let comp = if act.starts_with('.') {
            format!("{pkg}/{pkg}{act}")
        } else {
            format!("{pkg}/{act}")
        };
        let _ = Command::new(&adb)
            .args(["-s", &target, "shell", "am", "start", "-n", &comp])
            .output();
    }
    Ok(format!("Installed and launched {pkg} inside Tier 2 MicroVM ({target})."))
}

/// Lists active APVM-related processes (`apvm`, `renpy`, `godot`, `love`, `qemu`) with PID & Working Set MB.
pub fn list_active_apvm_processes() -> Vec<(u32, String, f64)> {
    let out = Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            "Get-Process | Where-Object { $_.ProcessName -match '^(apvm|renpy|godot|love|qemu-system)' } | ForEach-Object { \"$($_.Id)|$($_.ProcessName)|$([math]::Round($_.WorkingSet64/1MB, 1))\" }",
        ])
        .output();
    let Ok(o) = out else {
        return Vec::new();
    };
    String::from_utf8_lossy(&o.stdout)
        .lines()
        .filter_map(|line| {
            let mut parts = line.trim().splitn(3, '|');
            let pid = parts.next()?.parse::<u32>().ok()?;
            let name = parts.next()?.to_string();
            let mb = parts.next()?.parse::<f64>().ok()?;
            Some((pid, name, mb))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_guest_ram_cap_safely() {
        assert_eq!(recommend_guest_ram_mb(4024), 512);
        assert_eq!(recommend_guest_ram_mb(6000), 768);
        assert_eq!(recommend_guest_ram_mb(16384), 1024);
    }

    #[test]
    fn builds_whpx_aehd_hax_and_tcg_qemu_args() {
        let base = MicroVmConfig {
            qemu_path: PathBuf::from("qemu.exe"),
            guest_image_path: Some(PathBuf::from("android.qcow2")),
            guest_iso_path: Some(PathBuf::from("android-x86_64-9.0-r2.iso")),
            ram_mb: 512,
            cpus: 2,
            accel: AccelKind::Whpx,
            window_title: "Test".into(),
            adb_forward_port: 5555,
        };
        let whpx_args = build_qemu_args(&base);
        assert!(whpx_args.contains(&"whpx".to_string()));
        assert!(whpx_args.contains(&"host".to_string()));
        assert!(whpx_args.contains(&"512M".to_string()));
        assert!(whpx_args.contains(&"-no-reboot".to_string()));
        assert!(whpx_args.contains(&"-cdrom".to_string()));

        let aehd_args = build_qemu_args(&MicroVmConfig {
            accel: AccelKind::Aehd,
            ..base.clone()
        });
        assert!(aehd_args.contains(&"aehd".to_string()));
        assert!(aehd_args.contains(&"host".to_string()));

        let hax_args = build_qemu_args(&MicroVmConfig {
            accel: AccelKind::Hax,
            ..base.clone()
        });
        assert!(hax_args.contains(&"hax".to_string()));
        assert!(hax_args.contains(&"host".to_string()));

        let tcg_args = build_qemu_args(&MicroVmConfig {
            accel: AccelKind::Tcg,
            ..base
        });
        assert!(tcg_args.contains(&"tcg,thread=multi".to_string()));
        assert!(!tcg_args.contains(&"host".to_string()));
    }

    #[test]
    fn selects_fastest_supported_accel() {
        let all = vec!["tcg".into(), "whpx".into(), "aehd".into(), "hax".into()];
        assert_eq!(select_accel(true, true, true, &all), AccelKind::Whpx);
        assert_eq!(select_accel(false, true, true, &all), AccelKind::Aehd);
        assert_eq!(select_accel(false, false, true, &all), AccelKind::Hax);
        assert_eq!(select_accel(false, false, false, &all), AccelKind::Tcg);

        let whpx_only = vec!["tcg".into(), "whpx".into()];
        assert_eq!(select_accel(false, true, true, &whpx_only), AccelKind::Tcg);
    }
}
