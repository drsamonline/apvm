//! Modern dark/light/midnight/high-contrast Win32 APVM Library GUI with:
//! - Easy Mode (novice) & Advanced Mode toggle
//! - Non-blocking background worker threads + real-time Progress Bar + togglable Verbose Log panel
//! - APK / XAPK / APKS / APKM drag-and-drop & file picker
//! - First-run dependency download prompt + Settings/Customisation dialog
//! - 32x32 app icons, Tier pills, live search, keyboard shortcuts, and clear wrapped tooltips.

use crate::settings_dlg::{show_settings_dialog, UiPrefs};
use std::sync::mpsc::Sender;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct LibraryEntry {
    pub package: String,
    pub tier: String,
    pub display: String,
    pub detail: String,
    pub easy_detail: String,
    pub icon_path: Option<String>,
    pub search_blob: String,
}

#[derive(Debug, Clone)]
pub enum WorkerMsg {
    Progress {
        pct: u32,
        text: String,
        log_line: Option<String>,
    },
    Done {
        result: Result<String, String>,
        reload_list: bool,
    },
}

#[derive(Clone)]
pub struct UiProgressSender {
    tx: Sender<WorkerMsg>,
    hwnd: usize,
}

impl UiProgressSender {
    pub fn new(tx: Sender<WorkerMsg>, hwnd: usize) -> Self {
        Self { tx, hwnd }
    }

    pub fn progress(&self, pct: u32, text: &str) {
        let _ = self.tx.send(WorkerMsg::Progress {
            pct,
            text: text.to_string(),
            log_line: Some(format!("[{pct:3}%] {text}")),
        });
        self.wake();
    }

    pub fn log(&self, line: &str) {
        let _ = self.tx.send(WorkerMsg::Progress {
            pct: 0,
            text: String::new(),
            log_line: Some(line.to_string()),
        });
        self.wake();
    }

    pub fn done(&self, result: Result<String, String>, reload_list: bool) {
        let _ = self.tx.send(WorkerMsg::Done {
            result,
            reload_list,
        });
        self.wake();
    }

    fn wake(&self) {
        #[cfg(windows)]
        unsafe {
            crate::winapi::PostMessageW(self.hwnd as crate::winapi::Hwnd, crate::winapi::WM_APP + 1, 0, 0);
        }
    }
}

pub struct LibraryCallbacks {
    pub load_prefs: Box<dyn Fn() -> UiPrefs>,
    pub save_prefs: Box<dyn Fn(&UiPrefs)>,
    pub list: Box<dyn Fn() -> Vec<LibraryEntry>>,
    pub install: Arc<dyn Fn(&str, UiProgressSender) -> Result<String, String> + Send + Sync>,
    pub launch: Arc<dyn Fn(&str, UiProgressSender) -> Result<String, String> + Send + Sync>,
    pub info: Box<dyn Fn(&str) -> Result<String, String>>,
    pub shortcut: Box<dyn Fn(&str) -> Result<String, String>>,
    pub open_data: Box<dyn Fn(&str) -> Result<String, String>>,
    pub toggle_net: Box<dyn Fn(&str) -> Result<String, String>>,
    pub backup: Box<dyn Fn(&str, &str) -> Result<String, String>>,
    pub remove: Box<dyn Fn(&str, bool) -> Result<String, String>>,
    pub engines: Arc<dyn Fn(bool, UiProgressSender) -> Result<String, String> + Send + Sync>,
    pub vm_whpx: Arc<dyn Fn(UiProgressSender) -> Result<String, String> + Send + Sync>,
    pub view_log: Box<dyn Fn() -> String>,
    pub set_file_assoc: Arc<dyn Fn(bool) -> Result<String, String> + Send + Sync>,
}

#[cfg(windows)]
mod imp {
    use super::*;
    use crate::winapi::*;
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::ptr;
    use std::sync::mpsc::{self, Receiver};

    const TIMER_RAM_ID: usize = 1;
    const WM_APP_WORKER: u32 = WM_APP + 1;
    const WM_APP_FIRST_RUN: u32 = WM_APP + 2;
    const RDW_INVALIDATE: u32 = 0x0001;
    const RDW_ERASE: u32 = 0x0004;
    const RDW_ALLCHILDREN: u32 = 0x0080;

    const ID_HEADER: u16 = 200;
    const ID_RAM_LABEL: u16 = 201;
    const ID_SEARCH: u16 = 202;
    const ID_LIST: u16 = 203;
    const ID_PROGRESS: u16 = 204;
    const ID_BTN_VERBOSE: u16 = 205;
    const ID_VERBOSE_LOG: u16 = 206;
    const ID_STATUS: u16 = 230;

    // Row 1 — App actions
    const ID_BTN_INSTALL: u16 = 210;
    const ID_BTN_LAUNCH: u16 = 211;
    const ID_BTN_INFO: u16 = 212;
    const ID_BTN_SHORTCUT: u16 = 213;
    const ID_BTN_DATA: u16 = 214;
    const ID_BTN_NET: u16 = 215;
    const ID_BTN_BACKUP: u16 = 216;
    const ID_BTN_REMOVE: u16 = 217;

    // Row 2 — Runtimes & tools
    const ID_BTN_ENGINES: u16 = 220;
    const ID_BTN_VM: u16 = 221;
    const ID_BTN_SETTINGS: u16 = 222;
    const ID_BTN_LOG: u16 = 223;
    const ID_BTN_MODE: u16 = 224;
    const ID_BTN_REFRESH: u16 = 225;

    struct ButtonDef {
        id: u16,
        row: u8,
        easy_visible: bool,
        easy_label: &'static str,
        adv_label: &'static str,
        tooltip: &'static str,
        variant: BtnVariant,
    }

    const BUTTONS: &[ButtonDef] = &[
        ButtonDef {
            id: ID_BTN_INSTALL,
            row: 0,
            easy_visible: true,
            easy_label: "+ Add App / Game",
            adv_label: "+ Install APK/XAPK",
            tooltip: "Browse for an Android .apk, .xapk, .apks, or .apkm file to install into APVM's portable sandbox (Ctrl+O, or drag & drop).",
            variant: BtnVariant::Primary,
        },
        ButtonDef {
            id: ID_BTN_LAUNCH,
            row: 0,
            easy_visible: true,
            easy_label: "Play",
            adv_label: "Launch",
            tooltip: "Start the selected app or game. Automatically uses native XML UI, Edge WebView2, or Ren'Py/Godot/LÖVE2D PC bridges (Enter).",
            variant: BtnVariant::Primary,
        },
        ButtonDef {
            id: ID_BTN_INFO,
            row: 0,
            easy_visible: true,
            easy_label: "Details",
            adv_label: "Info",
            tooltip: "Show compatibility report: bundle format, ABIs, engines, SDK levels, signer info, sandbox size, and warnings.",
            variant: BtnVariant::Secondary,
        },
        ButtonDef {
            id: ID_BTN_SHORTCUT,
            row: 0,
            easy_visible: false,
            easy_label: "Shortcut",
            adv_label: "Shortcut",
            tooltip: "Create a Windows Desktop .lnk shortcut with the app's extracted .ico icon for one-click launch.",
            variant: BtnVariant::Secondary,
        },
        ButtonDef {
            id: ID_BTN_DATA,
            row: 0,
            easy_visible: false,
            easy_label: "Data Folder",
            adv_label: "Data Folder",
            tooltip: "Open this app's isolated sandbox folder (APK, SharedPreferences, SQLite DBs, OBBs, extracted game assets).",
            variant: BtnVariant::Secondary,
        },
        ButtonDef {
            id: ID_BTN_NET,
            row: 0,
            easy_visible: false,
            easy_label: "Toggle Net",
            adv_label: "Toggle Net",
            tooltip: "Switch per-app internet permission between ON and OFFLINE inside APVM.",
            variant: BtnVariant::Secondary,
        },
        ButtonDef {
            id: ID_BTN_BACKUP,
            row: 0,
            easy_visible: false,
            easy_label: "Backup",
            adv_label: "Backup",
            tooltip: "Export this app's save files, preferences, and databases to a portable .zip backup.",
            variant: BtnVariant::Secondary,
        },
        ButtonDef {
            id: ID_BTN_REMOVE,
            row: 0,
            easy_visible: true,
            easy_label: "Remove",
            adv_label: "Remove",
            tooltip: "Uninstall the selected app and delete its sandbox folder after confirmation (Delete).",
            variant: BtnVariant::Danger,
        },
        ButtonDef {
            id: ID_BTN_ENGINES,
            row: 1,
            easy_visible: false,
            easy_label: "Engines",
            adv_label: "Engines / Deps",
            tooltip: "Check or download portable Ren'Py 7/8, Godot 3/4, and LÖVE2D Windows runners — zero WSL or Android VM!",
            variant: BtnVariant::Secondary,
        },
        ButtonDef {
            id: ID_BTN_VM,
            row: 1,
            easy_visible: false,
            easy_label: "WHPX / VM",
            adv_label: "WHPX / VM",
            tooltip: "Check PC VT-x/WHPX support, enable Windows Hypervisor Platform (no WSL), or stage portable QEMU + Android-x86 Lite.",
            variant: BtnVariant::Secondary,
        },
        ButtonDef {
            id: ID_BTN_SETTINGS,
            row: 1,
            easy_visible: true,
            easy_label: "Settings",
            adv_label: "Settings",
            tooltip: "Customize theme (Dark/Light/Midnight/High Contrast), Easy/Advanced Mode, download policy, Dalvik heap cap, and file associations.",
            variant: BtnVariant::Secondary,
        },
        ButtonDef {
            id: ID_BTN_LOG,
            row: 1,
            easy_visible: false,
            easy_label: "View Log",
            adv_label: "View Log",
            tooltip: "Open the rotating APVM log (data\\logs\\apvm.log) in a viewer dialog.",
            variant: BtnVariant::Secondary,
        },
        ButtonDef {
            id: ID_BTN_MODE,
            row: 1,
            easy_visible: true,
            easy_label: "Advanced Mode",
            adv_label: "Easy Mode",
            tooltip: "Toggle between Easy Mode (simple buttons for beginners) and Advanced Mode (all power tools).",
            variant: BtnVariant::Secondary,
        },
        ButtonDef {
            id: ID_BTN_REFRESH,
            row: 1,
            easy_visible: false,
            easy_label: "Refresh",
            adv_label: "Refresh",
            tooltip: "Rescan data\\apps\\ and update app icons, list, and RAM readout (F5).",
            variant: BtnVariant::Secondary,
        },
    ];

    struct LibState {
        cb: LibraryCallbacks,
        prefs: UiPrefs,
        all_entries: Vec<LibraryEntry>,
        filtered_indices: Vec<usize>,
        icons: HashMap<String, Hicon>,
        hovered_btn: u16,
        theme: ThemePalette,
        busy: bool,
        progress_pct: u32,
        progress_text: String,
        tx: Sender<WorkerMsg>,
        rx: Receiver<WorkerMsg>,
        header: Hwnd,
        ram_lbl: Hwnd,
        search: Hwnd,
        listbox: Hwnd,
        progress_bar: Hwnd,
        btn_verbose: Hwnd,
        verbose_edit: Hwnd,
        tooltip: Hwnd,
        buttons: Vec<(u16, u8, Hwnd)>,
        status: Hwnd,
        font_body: Hfont,
        font_bold: Hfont,
        font_small: Hfont,
        br_bg: Hbrush,
        br_surface: Hbrush,
    }

    fn resolve_theme(prefs: &UiPrefs) -> ThemePalette {
        match prefs.theme.as_str() {
            "light" => THEME_LIGHT,
            "midnight" => THEME_MIDNIGHT,
            "contrast" => THEME_HIGH_CONTRAST,
            "dark" => THEME_DARK,
            _ => {
                if system_prefers_dark() {
                    THEME_DARK
                } else {
                    THEME_LIGHT
                }
            }
        }
    }

    fn theme_display_name(prefs: &UiPrefs) -> &'static str {
        match prefs.theme.as_str() {
            "light" => "Light",
            "midnight" => "Midnight",
            "contrast" => "High Contrast",
            "dark" => "Dark",
            _ => {
                if system_prefers_dark() {
                    "System Dark"
                } else {
                    "System Light"
                }
            }
        }
    }

    impl LibState {
        unsafe fn clear_icons(&mut self) {
            for (_, ic) in self.icons.drain() {
                if !ic.is_null() {
                    DestroyIcon(ic);
                }
            }
        }

        unsafe fn load_icon_for(&mut self, pkg: &str, path: Option<&str>) -> Hicon {
            if let Some(&ic) = self.icons.get(pkg) {
                return ic;
            }
            let Some(p) = path else {
                return ptr::null_mut();
            };
            let wp = wide(p);
            let h = LoadImageW(ptr::null_mut(), wp.as_ptr(), IMAGE_ICON, 32, 32, LR_LOADFROMFILE);
            if !h.is_null() {
                self.icons.insert(pkg.to_string(), h);
            }
            h
        }

        unsafe fn apply_theme(&mut self, hwnd: Hwnd) {
            self.theme = resolve_theme(&self.prefs);
            if !self.br_bg.is_null() {
                DeleteObject(self.br_bg);
            }
            if !self.br_surface.is_null() {
                DeleteObject(self.br_surface);
            }
            self.br_bg = CreateSolidBrush(self.theme.bg);
            self.br_surface = CreateSolidBrush(self.theme.surface);
            set_titlebar_theme(hwnd, self.theme.is_dark);
            RedrawWindow(
                hwnd,
                ptr::null(),
                ptr::null_mut(),
                RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN,
            );
        }

        unsafe fn append_verbose(&self, line: &str) {
            if line.is_empty() {
                return;
            }
            let len = GetWindowTextLengthW(self.verbose_edit);
            SendMessageW(self.verbose_edit, EM_SETSEL, len as usize, len as isize);
            let w = wide(&format!("{line}\r\n"));
            SendMessageW(self.verbose_edit, EM_REPLACESEL, 0, w.as_ptr() as isize);
            SendMessageW(self.verbose_edit, EM_SCROLLCARET, 0, 0);
        }
    }

    fn ram_text(prefs: &UiPrefs) -> String {
        let tname = theme_display_name(prefs);
        let mode = if prefs.easy_mode { "Easy Mode" } else { "Advanced" };
        unsafe {
            let mut ms = std::mem::zeroed::<MemoryStatusEx>();
            ms.dw_length = std::mem::size_of::<MemoryStatusEx>() as u32;
            if GlobalMemoryStatusEx(&mut ms) != 0 {
                let avail_gb = ms.ull_avail_phys as f64 / (1024.0 * 1024.0 * 1024.0);
                let total_gb = ms.ull_total_phys as f64 / (1024.0 * 1024.0 * 1024.0);
                format!(
                    "Host RAM Free: {avail_gb:.2} / {total_gb:.2} GB  •  Load: {}%  •  {mode}  •  {tname}",
                    ms.dw_memory_load
                )
            } else {
                format!("Zero-WSL Portable Runtime  •  {mode}  •  {tname}")
            }
        }
    }

    unsafe fn set_status(st: &LibState, msg: &str) {
        let w = wide(msg);
        SetWindowTextW(st.status, w.as_ptr());
    }

    unsafe fn get_search_query(search: Hwnd) -> String {
        let len = GetWindowTextLengthW(search);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; len as usize + 1];
        let n = GetWindowTextW(search, buf.as_mut_ptr(), len + 1);
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
            .trim()
            .to_ascii_lowercase()
    }

    unsafe fn apply_filter(st: &mut LibState) {
        let q = get_search_query(st.search);
        st.filtered_indices.clear();
        SendMessageW(st.listbox, LB_RESETCONTENT, 0, 0);
        for (i, e) in st.all_entries.iter().enumerate() {
            if q.is_empty() || e.search_blob.contains(&q) {
                st.filtered_indices.push(i);
                let w = wide(&e.display);
                SendMessageW(st.listbox, LB_ADDSTRING, 0, w.as_ptr() as isize);
            }
        }
        if !st.filtered_indices.is_empty() {
            SendMessageW(st.listbox, LB_SETCURSEL, 0, 0);
        }
    }

    unsafe fn reload_list(st: &mut LibState) {
        st.clear_icons();
        st.all_entries = (st.cb.list)();
        apply_filter(st);
    }

    unsafe fn selected_entry(st: &LibState) -> Option<&LibraryEntry> {
        let idx = SendMessageW(st.listbox, LB_GETCURSEL, 0, 0);
        if idx >= 0 {
            let real = *st.filtered_indices.get(idx as usize)?;
            st.all_entries.get(real)
        } else {
            None
        }
    }

    unsafe fn pick_apk(owner: Hwnd) -> Option<String> {
        let mut buf = vec![0u16; 512];
        let filter: Vec<u16> =
            "Android Packages (*.apk;*.xapk;*.apks;*.apkm)\0*.apk;*.xapk;*.apks;*.apkm\0All Files (*.*)\0*.*\0\0"
                .encode_utf16()
                .collect();
        let title = wide("Select Android APK / XAPK / APKS / APKM to install");
        let mut ofn = std::mem::zeroed::<OpenFileNameW>();
        ofn.l_struct_size = std::mem::size_of::<OpenFileNameW>() as u32;
        ofn.hwnd_owner = owner;
        ofn.lpstr_filter = filter.as_ptr();
        ofn.lpstr_file = buf.as_mut_ptr();
        ofn.n_max_file = buf.len() as u32;
        ofn.lpstr_title = title.as_ptr();
        ofn.flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST;
        if GetOpenFileNameW(&mut ofn) != 0 {
            let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            Some(String::from_utf16_lossy(&buf[..end]))
        } else {
            None
        }
    }

    unsafe fn pick_backup_save(owner: Hwnd, pkg: &str) -> Option<String> {
        let mut buf = vec![0u16; 512];
        let def = format!("{pkg}-backup.zip");
        for (i, u) in def.encode_utf16().enumerate().take(500) {
            buf[i] = u;
        }
        let filter: Vec<u16> = "ZIP Archive (*.zip)\0*.zip\0\0".encode_utf16().collect();
        let title = wide("Save APVM Sandbox Backup");
        let mut ofn = std::mem::zeroed::<OpenFileNameW>();
        ofn.l_struct_size = std::mem::size_of::<OpenFileNameW>() as u32;
        ofn.hwnd_owner = owner;
        ofn.lpstr_filter = filter.as_ptr();
        ofn.lpstr_file = buf.as_mut_ptr();
        ofn.n_max_file = buf.len() as u32;
        ofn.lpstr_title = title.as_ptr();
        ofn.flags = OFN_PATHMUSTEXIST;
        if GetSaveFileNameW(&mut ofn) != 0 {
            let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            Some(String::from_utf16_lossy(&buf[..end]))
        } else {
            None
        }
    }

    unsafe fn draw_list_item(dis: &DrawItemStruct, st: &mut LibState) {
        if dis.item_id == u32::MAX {
            return;
        }
        let Some(&real_idx) = st.filtered_indices.get(dis.item_id as usize) else {
            return;
        };
        let (pkg, tier, display, detail, ic_path) = {
            let e = &st.all_entries[real_idx];
            (
                e.package.clone(),
                e.tier.clone(),
                e.display.clone(),
                if st.prefs.easy_mode {
                    e.easy_detail.clone()
                } else {
                    e.detail.clone()
                },
                e.icon_path.clone(),
            )
        };
        let selected = (dis.item_state & ODS_SELECTED) != 0;
        let bg = CreateSolidBrush(if selected {
            st.theme.surface_alt
        } else {
            st.theme.surface
        });
        FillRect(dis.h_dc, &dis.rc_item, bg);
        DeleteObject(bg);

        let hicon = st.load_icon_for(&pkg, ic_path.as_deref());
        let text_left = if !hicon.is_null() {
            DrawIconEx(
                dis.h_dc,
                dis.rc_item.left + 12,
                dis.rc_item.top + 10,
                hicon,
                32,
                32,
                0,
                ptr::null_mut(),
                DI_NORMAL,
            );
            dis.rc_item.left + 54
        } else {
            dis.rc_item.left + 12
        };

        let pill_col = match tier.as_str() {
            "A" => COL_TIER_A,
            "B" => COL_TIER_B,
            "C" => COL_TIER_C,
            _ => COL_TIER_D,
        };
        let pill_w = if st.prefs.easy_mode { 76 } else { 60 };
        let pill_rect = WinRect {
            left: text_left,
            top: dis.rc_item.top + 14,
            right: text_left + pill_w,
            bottom: dis.rc_item.top + 36,
        };
        let pb = CreateSolidBrush(pill_col);
        let pp = CreatePen(PS_SOLID, 1, pill_col);
        let ob = SelectObject(dis.h_dc, pb);
        let op = SelectObject(dis.h_dc, pp);
        RoundRect(
            dis.h_dc,
            pill_rect.left,
            pill_rect.top,
            pill_rect.right,
            pill_rect.bottom,
            10,
            10,
        );
        SelectObject(dis.h_dc, op);
        SelectObject(dis.h_dc, ob);
        DeleteObject(pp);
        DeleteObject(pb);

        SetBkMode(dis.h_dc, TRANSPARENT);
        let old_f = SelectObject(dis.h_dc, st.font_small);
        SetTextColor(dis.h_dc, rgb(10, 12, 16));
        let mut pr = pill_rect;
        let pill_txt = if st.prefs.easy_mode {
            match tier.as_str() {
                "A" => "NATIVE",
                "B" => "WEBVIEW",
                "C" => "ENGINE/VM",
                _ => "LIMITED",
            }
            .to_string()
        } else {
            format!("TIER {tier}")
        };
        let wpill = wide(&pill_txt);
        DrawTextW(
            dis.h_dc,
            wpill.as_ptr(),
            -1,
            &mut pr,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );

        SelectObject(dis.h_dc, st.font_bold);
        SetTextColor(dis.h_dc, st.theme.text);
        let mut tr = WinRect {
            left: text_left + pill_w + 12,
            top: dis.rc_item.top + 7,
            right: dis.rc_item.right - 12,
            bottom: dis.rc_item.top + 27,
        };
        let wtitle = wide(&display);
        DrawTextW(
            dis.h_dc,
            wtitle.as_ptr(),
            -1,
            &mut tr,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );

        SelectObject(dis.h_dc, st.font_body);
        SetTextColor(dis.h_dc, st.theme.muted);
        let mut dr = WinRect {
            left: text_left + pill_w + 12,
            top: dis.rc_item.top + 27,
            right: dis.rc_item.right - 12,
            bottom: dis.rc_item.bottom - 5,
        };
        let wdet = wide(&detail);
        DrawTextW(
            dis.h_dc,
            wdet.as_ptr(),
            -1,
            &mut dr,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );

        let line_rc = WinRect {
            left: dis.rc_item.left + 10,
            top: dis.rc_item.bottom - 1,
            right: dis.rc_item.right - 10,
            bottom: dis.rc_item.bottom,
        };
        let db = CreateSolidBrush(st.theme.border);
        FillRect(dis.h_dc, &line_rc, db);
        DeleteObject(db);
        SelectObject(dis.h_dc, old_f);
    }

    unsafe fn layout_controls(hwnd: Hwnd, st: &LibState) {
        let mut r = WinRect {
            left: 0,
            top: 0,
            right: 920,
            bottom: 640,
        };
        GetClientRect(hwnd, &mut r);
        let cw = (r.right - r.left).max(720);
        let ch = (r.bottom - r.top).max(480);

        MoveWindow(st.header, 18, 12, cw - 36, 28, 1);
        MoveWindow(st.ram_lbl, 18, 40, cw - 36, 20, 1);
        MoveWindow(st.search, 18, 66, cw - 36, 26, 1);

        let verbose_h = if st.prefs.verbose_mode { 116 } else { 0 };
        let status_y = ch - 24 - verbose_h;
        let prog_y = status_y - 30;
        let gap = 8;

        if st.prefs.verbose_mode {
            ShowWindow(st.verbose_edit, SW_SHOW);
            MoveWindow(st.verbose_edit, 18, ch - verbose_h - 4, cw - 36, verbose_h - 6, 1);
        } else {
            ShowWindow(st.verbose_edit, SW_HIDE);
        }

        // Progress bar + Verbose toggle on the same row
        let vbtn_w = 124;
        MoveWindow(st.progress_bar, 18, prog_y, cw - 36 - vbtn_w - gap, 24, 1);
        MoveWindow(st.btn_verbose, cw - 18 - vbtn_w, prog_y, vbtn_w, 24, 1);
        MoveWindow(st.status, 18, status_y, cw - 36, 20, 1);

        if st.prefs.easy_mode {
            let row0_y = prog_y - 44;
            let list_y = 100;
            let list_h = (row0_y - list_y - 10).max(120);
            MoveWindow(st.listbox, 18, list_y, cw - 36, list_h, 1);

            let easy_btns: Vec<&(u16, u8, Hwnd)> = st
                .buttons
                .iter()
                .filter(|(id, _, _)| BUTTONS.iter().any(|d| d.id == *id && d.easy_visible))
                .collect();
            for &(id, _, bh) in &st.buttons {
                let vis = BUTTONS.iter().any(|d| d.id == id && d.easy_visible);
                ShowWindow(bh, if vis { SW_SHOW } else { SW_HIDE });
            }
            let n = easy_btns.len().max(1) as i32;
            let bw = ((cw - 36 - gap * (n - 1)) / n).max(84);
            for (i, &(_, _, bh)) in easy_btns.iter().enumerate() {
                MoveWindow(*bh, 18 + (i as i32) * (bw + gap), row0_y, bw, 36, 1);
            }
        } else {
            let row2_y = prog_y - 42;
            let row1_y = row2_y - 42;
            let list_y = 100;
            let list_h = (row1_y - list_y - 10).max(120);
            MoveWindow(st.listbox, 18, list_y, cw - 36, list_h, 1);

            for &(_, _, bh) in &st.buttons {
                ShowWindow(bh, SW_SHOW);
            }
            for row in 0..=1u8 {
                let row_btns: Vec<&(u16, u8, Hwnd)> =
                    st.buttons.iter().filter(|b| b.1 == row).collect();
                let n = row_btns.len().max(1) as i32;
                let bw = ((cw - 36 - gap * (n - 1)) / n).max(70);
                let y = if row == 0 { row1_y } else { row2_y };
                for (i, &(_, _, bh)) in row_btns.iter().enumerate() {
                    MoveWindow(*bh, 18 + (i as i32) * (bw + gap), y, bw, 34, 1);
                }
            }
        }
    }

    unsafe extern "system" fn btn_subclass_proc(
        hwnd: Hwnd,
        msg: u32,
        wp: Wparam,
        lp: Lparam,
        _id: usize,
        owner_ptr: usize,
    ) -> Lresult {
        let owner = owner_ptr as Hwnd;
        let ctrl_id = GetDlgCtrlID(hwnd) as u16;
        match msg {
            WM_MOUSEMOVE => {
                let p = GetWindowLongPtrW(owner, GWLP_USERDATA) as *mut LibState;
                if !p.is_null() {
                    let st = &mut *p;
                    if st.hovered_btn != ctrl_id {
                        st.hovered_btn = ctrl_id;
                        let mut tme = TrackMouseEventStruct {
                            cb_size: std::mem::size_of::<TrackMouseEventStruct>() as u32,
                            dw_flags: TME_LEAVE,
                            hwnd_track: hwnd,
                            dw_hover_time: 0,
                        };
                        TrackMouseEvent(&mut tme);
                        InvalidateRect(hwnd, ptr::null(), 0);
                    }
                }
            }
            WM_MOUSELEAVE => {
                let p = GetWindowLongPtrW(owner, GWLP_USERDATA) as *mut LibState;
                if !p.is_null() {
                    let st = &mut *p;
                    if st.hovered_btn == ctrl_id {
                        st.hovered_btn = 0;
                        InvalidateRect(hwnd, ptr::null(), 0);
                    }
                }
            }
            _ => {}
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }

    unsafe fn start_install_async(hwnd: Hwnd, st: &mut LibState, path: String) {
        if st.busy {
            set_status(st, "Another operation is currently running — please wait.");
            return;
        }
        st.busy = true;
        st.progress_pct = 2;
        st.progress_text = format!("Installing {path}...");
        InvalidateRect(st.progress_bar, ptr::null(), 0);
        set_status(st, &st.progress_text.clone());
        st.append_verbose(&format!("=== INSTALL START: {path} ==="));

        let cb = Arc::clone(&st.cb.install);
        let sender = UiProgressSender::new(st.tx.clone(), hwnd as usize);
        std::thread::spawn(move || {
            let res = cb(&path, sender.clone());
            sender.done(res, true);
        });
    }

    unsafe fn start_launch_async(hwnd: Hwnd, st: &mut LibState, pkg: String) {
        if st.busy {
            set_status(st, "Another operation is currently running — please wait.");
            return;
        }
        st.busy = true;
        st.progress_pct = 10;
        st.progress_text = format!("Preparing {pkg}...");
        InvalidateRect(st.progress_bar, ptr::null(), 0);
        set_status(st, &st.progress_text.clone());
        st.append_verbose(&format!("=== LAUNCH: {pkg} ==="));

        let cb = Arc::clone(&st.cb.launch);
        let sender = UiProgressSender::new(st.tx.clone(), hwnd as usize);
        std::thread::spawn(move || {
            let res = cb(&pkg, sender.clone());
            sender.done(res, false);
        });
    }

    unsafe fn start_engines_async(hwnd: Hwnd, st: &mut LibState, download_all: bool) {
        if st.busy {
            set_status(st, "Another operation is currently running — please wait.");
            return;
        }
        st.busy = true;
        st.progress_pct = 2;
        st.progress_text = if download_all {
            "Downloading portable game engines...".to_string()
        } else {
            "Checking portable engines...".to_string()
        };
        InvalidateRect(st.progress_bar, ptr::null(), 0);
        st.append_verbose("=== ENGINE MANAGER ===");

        let cb = Arc::clone(&st.cb.engines);
        let sender = UiProgressSender::new(st.tx.clone(), hwnd as usize);
        std::thread::spawn(move || {
            let res = cb(download_all, sender.clone());
            sender.done(res, false);
        });
    }

    unsafe fn start_vm_async(hwnd: Hwnd, st: &mut LibState) {
        if st.busy {
            set_status(st, "Another operation is currently running — please wait.");
            return;
        }
        st.busy = true;
        st.progress_pct = 5;
        st.progress_text = "Checking WHPX / Tier 2 VM...".to_string();
        InvalidateRect(st.progress_bar, ptr::null(), 0);
        st.append_verbose("=== WHPX / TIER 2 VM ===");

        let cb = Arc::clone(&st.cb.vm_whpx);
        let sender = UiProgressSender::new(st.tx.clone(), hwnd as usize);
        std::thread::spawn(move || {
            let res = cb(sender.clone());
            sender.done(res, false);
        });
    }

    unsafe fn do_action(hwnd: Hwnd, st: &mut LibState, id: u16) {
        match id {
            ID_BTN_INSTALL => {
                if let Some(path) = pick_apk(hwnd) {
                    start_install_async(hwnd, st, path);
                }
            }
            ID_BTN_LAUNCH => match selected_entry(st).map(|e| e.package.clone()) {
                Some(pkg) => start_launch_async(hwnd, st, pkg),
                None => set_status(st, "Select an app from the list first."),
            },
            ID_BTN_INFO => match selected_entry(st).map(|e| e.package.clone()) {
                Some(pkg) => match (st.cb.info)(&pkg) {
                    Ok(report) => show_message_box("APVM App Compatibility Info", &report, false),
                    Err(e) => set_status(st, &format!("Info error: {e}")),
                },
                None => set_status(st, "Select an app from the list first."),
            },
            ID_BTN_SHORTCUT => match selected_entry(st).map(|e| e.package.clone()) {
                Some(pkg) => {
                    let r = (st.cb.shortcut)(&pkg);
                    set_status(st, &r.unwrap_or_else(|e| format!("Error: {e}")));
                }
                None => set_status(st, "Select an app from the list first."),
            },
            ID_BTN_DATA => match selected_entry(st).map(|e| e.package.clone()) {
                Some(pkg) => {
                    let r = (st.cb.open_data)(&pkg);
                    set_status(st, &r.unwrap_or_else(|e| format!("Error: {e}")));
                }
                None => set_status(st, "Select an app from the list first."),
            },
            ID_BTN_NET => match selected_entry(st).map(|e| e.package.clone()) {
                Some(pkg) => {
                    let r = (st.cb.toggle_net)(&pkg);
                    reload_list(st);
                    set_status(st, &r.unwrap_or_else(|e| format!("Error: {e}")));
                }
                None => set_status(st, "Select an app from the list first."),
            },
            ID_BTN_BACKUP => match selected_entry(st).map(|e| e.package.clone()) {
                Some(pkg) => {
                    if let Some(dest) = pick_backup_save(hwnd, &pkg) {
                        let r = (st.cb.backup)(&pkg, &dest);
                        set_status(st, &r.unwrap_or_else(|e| format!("Backup error: {e}")));
                    }
                }
                None => set_status(st, "Select an app from the list first."),
            },
            ID_BTN_REMOVE => match selected_entry(st).map(|e| (e.package.clone(), e.display.clone())) {
                Some((pkg, disp)) => {
                    let prompt = format!(
                        "Remove '{disp}' ({pkg})?\n\n\
                         • YES    = Keep settings, save files & modified folders (restored if reinstalled)\n\
                         • NO     = Delete EVERYTHING permanently (app + saves + settings)\n\
                         • CANCEL = Keep app installed"
                    );
                    match show_yes_no_cancel("Remove App — Keep Saves?", &prompt) {
                        Some(keep_saves) => {
                            let r = (st.cb.remove)(&pkg, keep_saves);
                            reload_list(st);
                            set_status(st, &r.unwrap_or_else(|e| format!("Error: {e}")));
                        }
                        None => set_status(st, "Remove cancelled."),
                    }
                }
                None => set_status(st, "Select an app from the list first."),
            },
            ID_BTN_ENGINES => start_engines_async(hwnd, st, false),
            ID_BTN_VM => start_vm_async(hwnd, st),
            ID_BTN_SETTINGS => {
                let assoc_fn = Arc::clone(&st.cb.set_file_assoc);
                let cur = st.prefs.clone();
                if let Some(updated) = show_settings_dialog(
                    hwnd,
                    &cur,
                    Box::new(move |en| assoc_fn(en)),
                ) {
                    st.prefs = updated;
                    (st.cb.save_prefs)(&st.prefs);
                    st.apply_theme(hwnd);
                    layout_controls(hwnd, st);
                    let w = wide(&ram_text(&st.prefs));
                    SetWindowTextW(st.ram_lbl, w.as_ptr());
                    reload_list(st);
                    set_status(st, "Settings saved & applied.");
                }
            }
            ID_BTN_LOG => {
                let log_txt = (st.cb.view_log)();
                show_message_box("APVM Recent Log (data\\logs\\apvm.log)", &log_txt, false);
            }
            ID_BTN_MODE => {
                st.prefs.easy_mode = !st.prefs.easy_mode;
                (st.cb.save_prefs)(&st.prefs);
                layout_controls(hwnd, st);
                let w = wide(&ram_text(&st.prefs));
                SetWindowTextW(st.ram_lbl, w.as_ptr());
                InvalidateRect(st.listbox, ptr::null(), 1);
                set_status(
                    st,
                    if st.prefs.easy_mode {
                        "Switched to Easy Mode (Novice-friendly layout)."
                    } else {
                        "Switched to Advanced Mode (All power tools visible)."
                    },
                );
            }
            ID_BTN_VERBOSE => {
                st.prefs.verbose_mode = !st.prefs.verbose_mode;
                (st.cb.save_prefs)(&st.prefs);
                layout_controls(hwnd, st);
                InvalidateRect(st.btn_verbose, ptr::null(), 0);
                set_status(
                    st,
                    if st.prefs.verbose_mode {
                        "Verbose log panel enabled."
                    } else {
                        "Verbose log panel hidden."
                    },
                );
            }
            ID_BTN_REFRESH => {
                reload_list(st);
                set_status(
                    st,
                    &format!(
                        "Loaded {} app(s) ({} shown).",
                        st.all_entries.len(),
                        st.filtered_indices.len()
                    ),
                );
            }
            _ => {}
        }
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: Hwnd,
        msg: u32,
        wp: Wparam,
        lp: Lparam,
    ) -> Lresult {
        match msg {
            WM_CREATE => {
                let params = *(lp as *const *mut c_void);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, params as isize);
                0
            }
            WM_GETMINMAXINFO => {
                let mmi = &mut *(lp as *mut MinMaxInfo);
                mmi.pt_min_track_size.x = 760;
                mmi.pt_min_track_size.y = 500;
                0
            }
            WM_SIZE => {
                let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut LibState;
                if !p.is_null() {
                    layout_controls(hwnd, &*p);
                }
                0
            }
            WM_APP_FIRST_RUN => {
                let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut LibState;
                if !p.is_null() {
                    let st = &mut *p;
                    if !st.prefs.first_run_done {
                        let choice = show_yes_no_cancel(
                            "Welcome to APVM — First-Run Setup",
                            "APVM is 100% portable (no WSL, no heavy emulators).\n\n\
                             Would you like to download all optional portable game engine runners now?\n\
                             (Ren'Py 7 & 8, Godot 3 & 4, LÖVE2D — ~419 MB total)\n\n\
                             • YES = Download all engines now (with progress bar)\n\
                             • NO  = Download automatically only when an app needs one (Recommended)\n\
                             • CANCEL = Decide later",
                        );
                        match choice {
                            Some(true) => {
                                st.prefs.first_run_done = true;
                                st.prefs.download_policy = "all".to_string();
                                (st.cb.save_prefs)(&st.prefs);
                                start_engines_async(hwnd, st, true);
                            }
                            Some(false) => {
                                st.prefs.first_run_done = true;
                                st.prefs.download_policy = "on_demand".to_string();
                                (st.cb.save_prefs)(&st.prefs);
                                set_status(st, "On-demand dependency downloads enabled. Ready!");
                            }
                            None => {}
                        }
                    }
                }
                0
            }
            WM_APP_WORKER => {
                let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut LibState;
                if !p.is_null() {
                    let st = &mut *p;
                    while let Ok(wmsg) = st.rx.try_recv() {
                        match wmsg {
                            WorkerMsg::Progress { pct, text, log_line } => {
                                if !text.is_empty() {
                                    st.progress_pct = pct;
                                    st.progress_text = text.clone();
                                    set_status(st, &text);
                                    InvalidateRect(st.progress_bar, ptr::null(), 0);
                                }
                                if let Some(line) = log_line {
                                    st.append_verbose(&line);
                                }
                            }
                            WorkerMsg::Done { result, reload_list: do_reload } => {
                                st.busy = false;
                                match result {
                                    Ok(msg) => {
                                        st.progress_pct = 100;
                                        st.progress_text = "Done".to_string();
                                        st.append_verbose(&format!("OK: {msg}"));
                                        if do_reload {
                                            reload_list(st);
                                        }
                                        set_status(st, &msg);
                                    }
                                    Err(err) => {
                                        st.progress_pct = 0;
                                        st.progress_text = "Idle".to_string();
                                        st.append_verbose(&format!("ERROR: {err}"));
                                        set_status(st, &format!("Error: {err}"));
                                    }
                                }
                                InvalidateRect(st.progress_bar, ptr::null(), 0);
                            }
                        }
                    }
                }
                0
            }
            WM_CTLCOLORSTATIC => {
                let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut LibState;
                if !p.is_null() {
                    let st = &*p;
                    let hdc = wp as Hdc;
                    let ctrl = lp as Hwnd;
                    SetBkMode(hdc, TRANSPARENT);
                    SetTextColor(
                        hdc,
                        if ctrl == st.header {
                            st.theme.text
                        } else {
                            st.theme.muted
                        },
                    );
                    return st.br_bg as Lresult;
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_CTLCOLORLISTBOX | WM_CTLCOLOREDIT => {
                let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut LibState;
                if !p.is_null() {
                    let st = &*p;
                    SetBkColor(wp as Hdc, st.theme.surface);
                    SetTextColor(wp as Hdc, st.theme.text);
                    return st.br_surface as Lresult;
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_DRAWITEM => {
                let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut LibState;
                if !p.is_null() {
                    let st = &mut *p;
                    let dis = &*(lp as *const DrawItemStruct);
                    if dis.ctl_id == ID_LIST as u32 {
                        draw_list_item(dis, st);
                        return 1;
                    }
                    if dis.ctl_id == ID_PROGRESS as u32 {
                        let lbl = if st.busy {
                            format!("{}%  •  {}", st.progress_pct, st.progress_text)
                        } else if st.progress_pct >= 100 {
                            "100%  •  Ready".to_string()
                        } else {
                            "Ready (0%)".to_string()
                        };
                        draw_progress_bar(dis, st.progress_pct, &lbl, st.font_small, &st.theme);
                        return 1;
                    }
                    if dis.ctl_id == ID_BTN_VERBOSE as u32 {
                        let lbl = if st.prefs.verbose_mode {
                            "Verbose: ON"
                        } else {
                            "Verbose: OFF"
                        };
                        let hovered = st.hovered_btn == ID_BTN_VERBOSE;
                        draw_modern_button_themed(
                            dis,
                            lbl,
                            if st.prefs.verbose_mode {
                                BtnVariant::Primary
                            } else {
                                BtnVariant::Secondary
                            },
                            st.font_small,
                            &st.theme,
                            hovered,
                        );
                        return 1;
                    }
                    if let Some(def) = BUTTONS.iter().find(|b| b.id as u32 == dis.ctl_id) {
                        let hovered = st.hovered_btn == def.id;
                        let lbl = if st.prefs.easy_mode {
                            def.easy_label
                        } else {
                            def.adv_label
                        };
                        draw_modern_button_themed(
                            dis,
                            lbl,
                            def.variant,
                            st.font_bold,
                            &st.theme,
                            hovered,
                        );
                        return 1;
                    }
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_TIMER => {
                let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut LibState;
                if !p.is_null() {
                    let st = &*p;
                    let w = wide(&ram_text(&st.prefs));
                    SetWindowTextW(st.ram_lbl, w.as_ptr());
                }
                0
            }
            WM_DROPFILES => {
                let hdrop = wp as Hdrop;
                let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut LibState;
                if !p.is_null() {
                    let st = &mut *p;
                    let count = DragQueryFileW(hdrop, u32::MAX, ptr::null_mut(), 0);
                    let mut picked: Option<String> = None;
                    for i in 0..count {
                        let len = DragQueryFileW(hdrop, i, ptr::null_mut(), 0);
                        let mut buf = vec![0u16; len as usize + 1];
                        DragQueryFileW(hdrop, i, buf.as_mut_ptr(), len + 1);
                        let path = String::from_utf16_lossy(&buf[..len as usize]);
                        let low = path.to_ascii_lowercase();
                        if low.ends_with(".apk")
                            || low.ends_with(".xapk")
                            || low.ends_with(".apks")
                            || low.ends_with(".apkm")
                        {
                            picked = Some(path);
                            break;
                        }
                    }
                    if let Some(path) = picked {
                        start_install_async(hwnd, st, path);
                    } else {
                        set_status(st, "Drop a .apk, .xapk, .apks, or .apkm file to install.");
                    }
                }
                DragFinish(hdrop);
                0
            }
            WM_COMMAND => {
                let id = (wp & 0xFFFF) as u16;
                let code = (wp >> 16) & 0xFFFF;
                let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut LibState;
                if !p.is_null() {
                    let st = &mut *p;
                    if id == ID_SEARCH && code == EN_CHANGE {
                        apply_filter(st);
                        set_status(
                            st,
                            &format!(
                                "Showing {} of {} app(s).",
                                st.filtered_indices.len(),
                                st.all_entries.len()
                            ),
                        );
                    } else if id == ID_LIST && code == LBN_DBLCLK {
                        do_action(hwnd, st, ID_BTN_LAUNCH);
                    } else {
                        do_action(hwnd, st, id);
                    }
                }
                0
            }
            WM_DESTROY => {
                let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut LibState;
                if !p.is_null() {
                    (*p).clear_icons();
                }
                KillTimer(hwnd, TIMER_RAM_ID);
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }

    pub fn run(callbacks: LibraryCallbacks) -> Result<(), String> {
        enable_dpi_awareness();
        let prefs = (callbacks.load_prefs)();
        let theme = resolve_theme(&prefs);

        unsafe {
            let inst = GetModuleHandleW(ptr::null());
            let br_bg = CreateSolidBrush(theme.bg);
            let br_surface = CreateSolidBrush(theme.surface);

            let app_icon = create_apvm_icon();
            let cls = wide("APVM_Modern_Library_v3");
            let wc = WndClassExW {
                cb_size: std::mem::size_of::<WndClassExW>() as u32,
                style: 0,
                lpfn_wnd_proc: Some(wnd_proc),
                cb_cls_extra: 0,
                cb_wnd_extra: 0,
                h_instance: inst,
                h_icon: app_icon,
                h_cursor: LoadCursorW(ptr::null_mut(), IDC_ARROW as *const u16),
                hbr_background: br_bg,
                lpsz_menu_name: ptr::null(),
                lpsz_class_name: cls.as_ptr(),
                h_icon_sm: app_icon,
            };
            RegisterClassExW(&wc);

            let face = wide("Segoe UI");
            let font_small = CreateFontW(-11, 0, 0, 0, 700, 0, 0, 0, 0, 0, 0, 0, 0, face.as_ptr());
            let font_body = CreateFontW(-13, 0, 0, 0, 400, 0, 0, 0, 0, 0, 0, 0, 0, face.as_ptr());
            let font_bold = CreateFontW(-13, 0, 0, 0, 600, 0, 0, 0, 0, 0, 0, 0, 0, face.as_ptr());
            let font_title = CreateFontW(-20, 0, 0, 0, 700, 0, 0, 0, 0, 0, 0, 0, 0, face.as_ptr());

            let (tx, rx) = mpsc::channel();
            let mut st = Box::new(LibState {
                cb: callbacks,
                prefs: prefs.clone(),
                all_entries: Vec::new(),
                filtered_indices: Vec::new(),
                icons: HashMap::new(),
                hovered_btn: 0,
                theme,
                busy: false,
                progress_pct: 0,
                progress_text: "Ready".to_string(),
                tx,
                rx,
                header: ptr::null_mut(),
                ram_lbl: ptr::null_mut(),
                search: ptr::null_mut(),
                listbox: ptr::null_mut(),
                progress_bar: ptr::null_mut(),
                btn_verbose: ptr::null_mut(),
                verbose_edit: ptr::null_mut(),
                tooltip: ptr::null_mut(),
                buttons: Vec::new(),
                status: ptr::null_mut(),
                font_body,
                font_bold,
                font_small,
                br_bg,
                br_surface,
            });

            let wtitle = wide("APVM — Portable Android APK & Game Runner");
            let hwnd = CreateWindowExW(
                0,
                cls.as_ptr(),
                wtitle.as_ptr(),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                940,
                640,
                ptr::null_mut(),
                ptr::null_mut(),
                inst,
                (&mut *st as *mut LibState) as *mut c_void,
            );
            if hwnd.is_null() {
                DeleteObject(font_small);
                DeleteObject(font_body);
                DeleteObject(font_bold);
                DeleteObject(font_title);
                DeleteObject(br_bg);
                DeleteObject(br_surface);
                return Err("CreateWindowExW failed".to_string());
            }

            set_titlebar_theme(hwnd, theme.is_dark);
            st.tooltip = create_tooltip_window(hwnd, inst);

            let wstatic = wide("STATIC");
            let whdr = wide("APVM App & Game Library");
            st.header = CreateWindowExW(
                0,
                wstatic.as_ptr(),
                whdr.as_ptr(),
                WS_CHILD | WS_VISIBLE | SS_LEFT,
                18,
                12,
                880,
                28,
                hwnd,
                ID_HEADER as usize as Hmenu,
                inst,
                ptr::null_mut(),
            );
            SendMessageW(st.header, WM_SETFONT, font_title as usize, 1);

            let wram = wide(&ram_text(&st.prefs));
            st.ram_lbl = CreateWindowExW(
                0,
                wstatic.as_ptr(),
                wram.as_ptr(),
                WS_CHILD | WS_VISIBLE | SS_LEFT,
                18,
                40,
                880,
                20,
                hwnd,
                ID_RAM_LABEL as usize as Hmenu,
                inst,
                ptr::null_mut(),
            );
            SendMessageW(st.ram_lbl, WM_SETFONT, font_body as usize, 1);

            let wedit = wide("EDIT");
            let wempty = wide("");
            st.search = CreateWindowExW(
                0,
                wedit.as_ptr(),
                wempty.as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL,
                18,
                66,
                880,
                26,
                hwnd,
                ID_SEARCH as usize as Hmenu,
                inst,
                ptr::null_mut(),
            );
            SendMessageW(st.search, WM_SETFONT, font_body as usize, 1);
            let wcue = wide("Search apps by name, package, engine (Ren'Py / Godot / LÖVE2D / Unity), or tier (Ctrl+F)...");
            SendMessageW(st.search, EM_SETCUEBANNER, 1, wcue.as_ptr() as isize);
            add_tooltip(
                st.tooltip,
                hwnd,
                st.search,
                inst,
                "Type to filter installed apps instantly by name, package, engine, or compatibility tier (Ctrl+F).",
            );

            let wlist = wide("LISTBOX");
            st.listbox = CreateWindowExW(
                0,
                wlist.as_ptr(),
                wempty.as_ptr(),
                WS_CHILD
                    | WS_VISIBLE
                    | WS_BORDER
                    | WS_VSCROLL
                    | WS_TABSTOP
                    | LBS_NOTIFY
                    | LBS_HASSTRINGS
                    | LBS_OWNERDRAWFIXED
                    | LBS_NOINTEGRALHEIGHT,
                18,
                100,
                880,
                340,
                hwnd,
                ID_LIST as usize as Hmenu,
                inst,
                ptr::null_mut(),
            );
            SendMessageW(st.listbox, WM_SETFONT, font_body as usize, 1);
            SendMessageW(st.listbox, LB_SETITEMHEIGHT, 0, 52);
            add_tooltip(
                st.tooltip,
                hwnd,
                st.listbox,
                inst,
                "Installed apps & games. Double-click or press Enter to launch; drag & drop .apk/.xapk/.apks/.apkm files anywhere here.",
            );

            let wbtn = wide("BUTTON");
            for def in BUTTONS {
                let wl = wide(if st.prefs.easy_mode {
                    def.easy_label
                } else {
                    def.adv_label
                });
                let bh = CreateWindowExW(
                    0,
                    wbtn.as_ptr(),
                    wl.as_ptr(),
                    WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
                    18,
                    460,
                    100,
                    34,
                    hwnd,
                    def.id as usize as Hmenu,
                    inst,
                    ptr::null_mut(),
                );
                SetWindowSubclass(bh, btn_subclass_proc, def.id as usize, hwnd as usize);
                add_tooltip(st.tooltip, hwnd, bh, inst, def.tooltip);
                st.buttons.push((def.id, def.row, bh));
            }

            st.progress_bar = CreateWindowExW(
                0,
                wstatic.as_ptr(),
                wempty.as_ptr(),
                WS_CHILD | WS_VISIBLE | SS_OWNERDRAW,
                18,
                500,
                720,
                24,
                hwnd,
                ID_PROGRESS as usize as Hmenu,
                inst,
                ptr::null_mut(),
            );
            add_tooltip(
                st.tooltip,
                hwnd,
                st.progress_bar,
                inst,
                "Live progress bar for APK/XAPK installation, asset extraction, and portable dependency downloads.",
            );

            st.btn_verbose = CreateWindowExW(
                0,
                wbtn.as_ptr(),
                wide("Verbose: OFF").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
                750,
                500,
                124,
                24,
                hwnd,
                ID_BTN_VERBOSE as usize as Hmenu,
                inst,
                ptr::null_mut(),
            );
            SetWindowSubclass(st.btn_verbose, btn_subclass_proc, ID_BTN_VERBOSE as usize, hwnd as usize);
            add_tooltip(
                st.tooltip,
                hwnd,
                st.btn_verbose,
                inst,
                "Toggle live Verbose Log console showing detailed download speeds, extraction steps, and diagnostics.",
            );

            let wstat = wide("Ready — drag & drop any .apk / .xapk here, hover any button for help, or press Ctrl+O / Enter / Delete / F5.");
            st.status = CreateWindowExW(
                0,
                wstatic.as_ptr(),
                wstat.as_ptr(),
                WS_CHILD | WS_VISIBLE | SS_LEFT | SS_CENTERIMAGE,
                18,
                530,
                880,
                20,
                hwnd,
                ID_STATUS as usize as Hmenu,
                inst,
                ptr::null_mut(),
            );
            SendMessageW(st.status, WM_SETFONT, font_body as usize, 1);

            st.verbose_edit = CreateWindowExW(
                0,
                wedit.as_ptr(),
                wide("APVM Verbose Log ready.\r\n").as_ptr(),
                WS_CHILD | WS_BORDER | WS_VSCROLL | ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL,
                18,
                554,
                880,
                100,
                hwnd,
                ID_VERBOSE_LOG as usize as Hmenu,
                inst,
                ptr::null_mut(),
            );
            SendMessageW(st.verbose_edit, WM_SETFONT, font_small as usize, 1);
            add_tooltip(
                st.tooltip,
                hwnd,
                st.verbose_edit,
                inst,
                "Live verbose output for downloads, APK/XAPK unpacking, and engine launches.",
            );

            DragAcceptFiles(hwnd, 1);
            SetTimer(hwnd, TIMER_RAM_ID, 3000, ptr::null_mut());
            reload_list(&mut st);
            layout_controls(hwnd, &st);
            ShowWindow(hwnd, SW_SHOW);
            UpdateWindow(hwnd);
            PostMessageW(hwnd, WM_APP_FIRST_RUN, 0, 0);

            let mut msg = std::mem::zeroed::<Msg>();
            while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
                if msg.message == WM_KEYDOWN {
                    let ctrl = (GetKeyState(VK_CONTROL) as u16 & 0x8000) != 0;
                    if ctrl && msg.w_param == VK_F as usize {
                        SetFocus(st.search);
                        continue;
                    } else if ctrl && msg.w_param == VK_O as usize {
                        do_action(hwnd, &mut st, ID_BTN_INSTALL);
                        continue;
                    } else if msg.w_param == VK_F5 {
                        do_action(hwnd, &mut st, ID_BTN_REFRESH);
                        continue;
                    } else if msg.w_param == VK_DELETE && msg.hwnd != st.search {
                        do_action(hwnd, &mut st, ID_BTN_REMOVE);
                        continue;
                    } else if msg.w_param == VK_RETURN && msg.hwnd == st.listbox {
                        do_action(hwnd, &mut st, ID_BTN_LAUNCH);
                        continue;
                    }
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            DeleteObject(font_small);
            DeleteObject(font_body);
            DeleteObject(font_bold);
            DeleteObject(font_title);
            DeleteObject(st.br_bg);
            DeleteObject(st.br_surface);
            if !app_icon.is_null() {
                DestroyIcon(app_icon);
            }
            Ok(())
        }
    }
}

/// Launches the modern Win32 APVM Library window.
pub fn run_library_gui(callbacks: LibraryCallbacks) -> Result<(), String> {
    #[cfg(windows)]
    {
        imp::run(callbacks)
    }
    #[cfg(not(windows))]
    {
        let _ = callbacks;
        Err("Win32 Library GUI is Windows-only".to_string())
    }
}
