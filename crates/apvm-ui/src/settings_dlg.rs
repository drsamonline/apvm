//! Themed pure-Win32 Settings & Customisation dialog for APVM.

#[derive(Debug, Clone)]
pub struct UiPrefs {
    pub first_run_done: bool,
    pub easy_mode: bool,
    pub theme: String, // "system" | "dark" | "light" | "midnight" | "contrast"
    pub download_policy: String, // "on_demand" | "all"
    pub default_heap_mb: usize,
    pub default_allow_internet: bool,
    pub verbose_mode: bool,
}

impl Default for UiPrefs {
    fn default() -> Self {
        Self {
            first_run_done: false,
            easy_mode: true,
            theme: "system".to_string(),
            download_policy: "on_demand".to_string(),
            default_heap_mb: 64,
            default_allow_internet: true,
            verbose_mode: false,
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::UiPrefs;
    use crate::winapi::*;
    use std::ffi::c_void;
    use std::ptr;

    const ID_BTN_THEME: u16 = 301;
    const ID_BTN_MODE: u16 = 302;
    const ID_BTN_POLICY: u16 = 303;
    const ID_BTN_HEAP: u16 = 304;
    const ID_BTN_NET: u16 = 305;
    const ID_BTN_VERBOSE: u16 = 306;
    const ID_BTN_ASSOC_ON: u16 = 307;
    const ID_BTN_ASSOC_OFF: u16 = 308;
    const ID_BTN_SAVE: u16 = 309;
    const ID_BTN_CANCEL: u16 = 310;

    struct DlgState {
        prefs: UiPrefs,
        saved: bool,
        theme: ThemePalette,
        font_bold: Hfont,
        br_bg: Hbrush,
        btn_theme: Hwnd,
        btn_mode: Hwnd,
        btn_policy: Hwnd,
        btn_heap: Hwnd,
        btn_net: Hwnd,
        btn_verbose: Hwnd,
        status: Hwnd,
        on_assoc: Box<dyn Fn(bool) -> Result<String, String>>,
    }

    fn theme_palette_for(name: &str) -> ThemePalette {
        match name {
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

    fn next_theme(cur: &str) -> &'static str {
        match cur {
            "system" => "dark",
            "dark" => "light",
            "light" => "midnight",
            "midnight" => "contrast",
            _ => "system",
        }
    }

    fn next_heap(cur: usize) -> usize {
        match cur {
            32 => 64,
            64 => 128,
            128 => 256,
            _ => 32,
        }
    }

    fn theme_label(t: &str) -> String {
        let name = match t {
            "system" => "System Auto",
            "dark" => "Dark Slate",
            "light" => "Light",
            "midnight" => "Midnight Blue",
            "contrast" => "High Contrast",
            _ => "System Auto",
        };
        format!("Theme: {name}")
    }

    unsafe fn refresh_labels(st: &DlgState) {
        SetWindowTextW(st.btn_theme, wide(&theme_label(&st.prefs.theme)).as_ptr());
        SetWindowTextW(
            st.btn_mode,
            wide(if st.prefs.easy_mode {
                "UI Mode: Easy (Novice)"
            } else {
                "UI Mode: Advanced"
            })
            .as_ptr(),
        );
        SetWindowTextW(
            st.btn_policy,
            wide(if st.prefs.download_policy == "all" {
                "Dependencies: Download All"
            } else {
                "Dependencies: On-Demand"
            })
            .as_ptr(),
        );
        SetWindowTextW(
            st.btn_heap,
            wide(&format!("Default Dalvik Heap: {} MB", st.prefs.default_heap_mb)).as_ptr(),
        );
        SetWindowTextW(
            st.btn_net,
            wide(if st.prefs.default_allow_internet {
                "New App Network: Allowed (ON)"
            } else {
                "New App Network: Offline (OFF)"
            })
            .as_ptr(),
        );
        SetWindowTextW(
            st.btn_verbose,
            wide(if st.prefs.verbose_mode {
                "Verbose Log Panel: ON"
            } else {
                "Verbose Log Panel: OFF"
            })
            .as_ptr(),
        );
    }

    unsafe extern "system" fn dlg_proc(hwnd: Hwnd, msg: u32, wp: Wparam, lp: Lparam) -> Lresult {
        match msg {
            WM_CREATE => {
                let params = *(lp as *const *mut c_void);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, params as isize);
                0
            }
            WM_CTLCOLORSTATIC => {
                let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DlgState;
                if !p.is_null() {
                    let st = &*p;
                    SetBkMode(wp as Hdc, TRANSPARENT);
                    SetTextColor(wp as Hdc, st.theme.text);
                    return st.br_bg as Lresult;
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_DRAWITEM => {
                let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DlgState;
                if !p.is_null() {
                    let st = &*p;
                    let dis = &*(lp as *const DrawItemStruct);
                    let id = dis.ctl_id as u16;
                    let (label, variant) = match id {
                        ID_BTN_THEME => (theme_label(&st.prefs.theme), BtnVariant::Secondary),
                        ID_BTN_MODE => (
                            if st.prefs.easy_mode {
                                "UI Mode: Easy (Novice)".to_string()
                            } else {
                                "UI Mode: Advanced".to_string()
                            },
                            BtnVariant::Secondary,
                        ),
                        ID_BTN_POLICY => (
                            if st.prefs.download_policy == "all" {
                                "Dependencies: Download All".to_string()
                            } else {
                                "Dependencies: On-Demand".to_string()
                            },
                            BtnVariant::Secondary,
                        ),
                        ID_BTN_HEAP => (
                            format!("Default Dalvik Heap: {} MB", st.prefs.default_heap_mb),
                            BtnVariant::Secondary,
                        ),
                        ID_BTN_NET => (
                            if st.prefs.default_allow_internet {
                                "New App Network: Allowed (ON)".to_string()
                            } else {
                                "New App Network: Offline (OFF)".to_string()
                            },
                            BtnVariant::Secondary,
                        ),
                        ID_BTN_VERBOSE => (
                            if st.prefs.verbose_mode {
                                "Verbose Log Panel: ON".to_string()
                            } else {
                                "Verbose Log Panel: OFF".to_string()
                            },
                            BtnVariant::Secondary,
                        ),
                        ID_BTN_ASSOC_ON => ("Register .apk / .xapk".to_string(), BtnVariant::Secondary),
                        ID_BTN_ASSOC_OFF => ("Unregister .apk / .xapk".to_string(), BtnVariant::Danger),
                        ID_BTN_SAVE => ("Save & Apply".to_string(), BtnVariant::Primary),
                        ID_BTN_CANCEL => ("Cancel".to_string(), BtnVariant::Secondary),
                        _ => (String::new(), BtnVariant::Secondary),
                    };
                    draw_modern_button_themed(dis, &label, variant, st.font_bold, &st.theme, false);
                    return 1;
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_COMMAND => {
                let id = (wp & 0xFFFF) as u16;
                let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut DlgState;
                if !p.is_null() {
                    let st = &mut *p;
                    match id {
                        ID_BTN_THEME => {
                            st.prefs.theme = next_theme(&st.prefs.theme).to_string();
                            st.theme = theme_palette_for(&st.prefs.theme);
                            DeleteObject(st.br_bg);
                            st.br_bg = CreateSolidBrush(st.theme.bg);
                            set_titlebar_theme(hwnd, st.theme.is_dark);
                            refresh_labels(st);
                            RedrawWindow(hwnd, ptr::null(), ptr::null_mut(), 0x0001 | 0x0004 | 0x0080);
                        }
                        ID_BTN_MODE => {
                            st.prefs.easy_mode = !st.prefs.easy_mode;
                            refresh_labels(st);
                            InvalidateRect(st.btn_mode, ptr::null(), 0);
                        }
                        ID_BTN_POLICY => {
                            st.prefs.download_policy = if st.prefs.download_policy == "all" {
                                "on_demand".to_string()
                            } else {
                                "all".to_string()
                            };
                            refresh_labels(st);
                            InvalidateRect(st.btn_policy, ptr::null(), 0);
                        }
                        ID_BTN_HEAP => {
                            st.prefs.default_heap_mb = next_heap(st.prefs.default_heap_mb);
                            refresh_labels(st);
                            InvalidateRect(st.btn_heap, ptr::null(), 0);
                        }
                        ID_BTN_NET => {
                            st.prefs.default_allow_internet = !st.prefs.default_allow_internet;
                            refresh_labels(st);
                            InvalidateRect(st.btn_net, ptr::null(), 0);
                        }
                        ID_BTN_VERBOSE => {
                            st.prefs.verbose_mode = !st.prefs.verbose_mode;
                            refresh_labels(st);
                            InvalidateRect(st.btn_verbose, ptr::null(), 0);
                        }
                        ID_BTN_ASSOC_ON => {
                            let msg = (st.on_assoc)(true).unwrap_or_else(|e| format!("Error: {e}"));
                            SetWindowTextW(st.status, wide(&msg).as_ptr());
                        }
                        ID_BTN_ASSOC_OFF => {
                            let msg = (st.on_assoc)(false).unwrap_or_else(|e| format!("Error: {e}"));
                            SetWindowTextW(st.status, wide(&msg).as_ptr());
                        }
                        ID_BTN_SAVE => {
                            st.saved = true;
                            PostQuitMessage(0);
                        }
                        ID_BTN_CANCEL => {
                            st.saved = false;
                            PostQuitMessage(0);
                        }
                        _ => {}
                    }
                }
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }

    /// # Safety
    /// `owner` must be a valid Win32 window handle or null.
    pub unsafe fn show(
        owner: Hwnd,
        current: &UiPrefs,
        on_assoc: Box<dyn Fn(bool) -> Result<String, String>>,
    ) -> Option<UiPrefs> {
        unsafe {
            EnableWindow(owner, 0);
            let inst = GetModuleHandleW(ptr::null());
            let theme = theme_palette_for(&current.theme);
            let br_bg = CreateSolidBrush(theme.bg);

            let cls = wide("APVM_Settings_Dlg_v1");
            let wc = WndClassExW {
                cb_size: std::mem::size_of::<WndClassExW>() as u32,
                style: 0,
                lpfn_wnd_proc: Some(dlg_proc),
                cb_cls_extra: 0,
                cb_wnd_extra: 0,
                h_instance: inst,
                h_icon: ptr::null_mut(),
                h_cursor: LoadCursorW(ptr::null_mut(), IDC_ARROW as *const u16),
                hbr_background: br_bg,
                lpsz_menu_name: ptr::null(),
                lpsz_class_name: cls.as_ptr(),
                h_icon_sm: ptr::null_mut(),
            };
            RegisterClassExW(&wc);

            let face = wide("Segoe UI");
            let font_body = CreateFontW(-13, 0, 0, 0, 400, 0, 0, 0, 0, 0, 0, 0, 0, face.as_ptr());
            let font_bold = CreateFontW(-13, 0, 0, 0, 600, 0, 0, 0, 0, 0, 0, 0, 0, face.as_ptr());

            let mut st = Box::new(DlgState {
                prefs: current.clone(),
                saved: false,
                theme,
                font_bold,
                br_bg,
                btn_theme: ptr::null_mut(),
                btn_mode: ptr::null_mut(),
                btn_policy: ptr::null_mut(),
                btn_heap: ptr::null_mut(),
                btn_net: ptr::null_mut(),
                btn_verbose: ptr::null_mut(),
                status: ptr::null_mut(),
                on_assoc,
            });

            let hwnd = CreateWindowExW(
                0,
                cls.as_ptr(),
                wide("APVM Settings & Customisation").as_ptr(),
                0x00C8_0000 | WS_VISIBLE, // WS_CAPTION | WS_SYSMENU | WS_VISIBLE
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                460,
                430,
                owner,
                ptr::null_mut(),
                inst,
                (&mut *st as *mut DlgState) as *mut c_void,
            );
            set_titlebar_theme(hwnd, theme.is_dark);

            let tip = create_tooltip_window(hwnd, inst);
            let wstatic = wide("STATIC");
            let wbtn = wide("BUTTON");

            let hdr = CreateWindowExW(
                0,
                wstatic.as_ptr(),
                wide("Click any option below to customize APVM (all settings stay portable in data\\config.json):").as_ptr(),
                WS_CHILD | WS_VISIBLE | SS_LEFT,
                18,
                14,
                410,
                34,
                hwnd,
                ptr::null_mut(),
                inst,
                ptr::null_mut(),
            );
            SendMessageW(hdr, WM_SETFONT, font_body as usize, 1);

            let mk_btn = |id: u16, x: i32, y: i32, w: i32, h: i32, tooltip: &str| -> Hwnd {
                let bh = CreateWindowExW(
                    0,
                    wbtn.as_ptr(),
                    wide("").as_ptr(),
                    WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
                    x,
                    y,
                    w,
                    h,
                    hwnd,
                    id as usize as Hmenu,
                    inst,
                    ptr::null_mut(),
                );
                add_tooltip(tip, hwnd, bh, inst, tooltip);
                bh
            };

            st.btn_theme = mk_btn(
                ID_BTN_THEME,
                18,
                54,
                410,
                34,
                "Cycle color theme: System Auto, Dark Slate, Light, Midnight Blue, or High Contrast.",
            );
            st.btn_mode = mk_btn(
                ID_BTN_MODE,
                18,
                96,
                410,
                34,
                "Easy Mode shows simple Play/Add/Remove buttons for beginners. Advanced Mode shows all power tools.",
            );
            st.btn_policy = mk_btn(
                ID_BTN_POLICY,
                18,
                138,
                410,
                34,
                "Choose whether APVM downloads game engines only when an app needs them (On-Demand) or all at once.",
            );
            st.btn_heap = mk_btn(
                ID_BTN_HEAP,
                18,
                180,
                410,
                34,
                "Default Dalvik VM memory cap per app (64 MB is recommended for 4 GB RAM laptops).",
            );
            st.btn_net = mk_btn(
                ID_BTN_NET,
                18,
                222,
                410,
                34,
                "Default internet permission for newly installed apps.",
            );
            st.btn_verbose = mk_btn(
                ID_BTN_VERBOSE,
                18,
                264,
                410,
                34,
                "Show or hide the live verbose log console at the bottom of the main window.",
            );

            let _b_on = mk_btn(
                ID_BTN_ASSOC_ON,
                18,
                308,
                200,
                32,
                "Associate .apk and .xapk files with APVM for the current Windows user (no Admin required).",
            );
            let _b_off = mk_btn(
                ID_BTN_ASSOC_OFF,
                228,
                308,
                200,
                32,
                "Remove APVM's .apk and .xapk file associations from your user account.",
            );

            st.status = CreateWindowExW(
                0,
                wstatic.as_ptr(),
                wide("").as_ptr(),
                WS_CHILD | WS_VISIBLE | SS_LEFT,
                18,
                344,
                410,
                18,
                hwnd,
                ptr::null_mut(),
                inst,
                ptr::null_mut(),
            );
            SendMessageW(st.status, WM_SETFONT, font_body as usize, 1);

            let _b_save = mk_btn(ID_BTN_SAVE, 18, 366, 200, 34, "Save settings and apply immediately.");
            let _b_cancel = mk_btn(ID_BTN_CANCEL, 228, 366, 200, 34, "Discard changes.");

            refresh_labels(&st);
            ShowWindow(hwnd, SW_SHOW);
            UpdateWindow(hwnd);

            let mut msg = std::mem::zeroed::<Msg>();
            while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
                if msg.message == WM_KEYDOWN && msg.w_param == VK_ESCAPE {
                    st.saved = false;
                    break;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            let result = if st.saved { Some(st.prefs.clone()) } else { None };
            EnableWindow(owner, 1);
            let _ = SetFocus(owner);
            DeleteObject(font_body);
            DeleteObject(font_bold);
            DeleteObject(st.br_bg);
            result
        }
    }
}

pub use imp::show as show_settings_dialog;
#[cfg(not(windows))]
pub unsafe fn show_settings_dialog(
    _owner: *mut std::ffi::c_void,
    current: &UiPrefs,
    _on_assoc: Box<dyn Fn(bool) -> Result<String, String>>,
) -> Option<UiPrefs> {
    Some(current.clone())
}
