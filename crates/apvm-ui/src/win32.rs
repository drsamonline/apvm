//! Modern dark flat Win32 host for APVM Tier 1 Android XML layouts.
//! Reuses shared FFI helpers from `winapi.rs` with native hover tooltips and dark title bar.

use crate::layout::{compute_layout, Rect, ViewKind, ViewNode};

#[cfg(windows)]
mod imp {
    use super::*;
    use crate::winapi::*;
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::ptr;

    const ID_BACK_BTN: u16 = 900;
    const ID_STATUS: u16 = 901;

    struct AppState {
        root: ViewNode,
        controls: HashMap<u16, Hwnd>,
        labels: HashMap<u16, String>,
        back_btn: Hwnd,
        status_bar: Hwnd,
        font_bold: Hfont,
        br_bg: Hbrush,
        br_surface: Hbrush,
        title_info: String,
    }

    unsafe fn create_controls(
        hwnd: Hwnd,
        inst: Hinstance,
        node: &ViewNode,
        font: Hfont,
        tooltip: Hwnd,
        controls: &mut HashMap<u16, Hwnd>,
        labels: &mut HashMap<u16, String>,
    ) {
        if !node.visible {
            return;
        }
        let class_and_style: Option<(&str, u32, &str)> = match node.kind {
            ViewKind::TextView | ViewKind::Toolbar | ViewKind::ImageView | ViewKind::WebView => {
                if node.text.trim().is_empty() {
                    None
                } else {
                    Some((
                        "STATIC",
                        WS_CHILD
                            | WS_VISIBLE
                            | if matches!(node.kind, ViewKind::Toolbar) {
                                SS_CENTER | SS_CENTERIMAGE
                            } else {
                                SS_LEFT
                            },
                        "",
                    ))
                }
            }
            ViewKind::Button => Some((
                "BUTTON",
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON,
                "Triggers the Android View click event.",
            )),
            ViewKind::CheckBox => Some((
                "BUTTON",
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_AUTOCHECKBOX,
                "Toggles this Android CheckBox / Switch control.",
            )),
            ViewKind::EditText => Some((
                "EDIT",
                WS_CHILD | WS_VISIBLE | WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL,
                "Android EditText input field.",
            )),
            ViewKind::ListView => Some((
                "LISTBOX",
                WS_CHILD | WS_VISIBLE | WS_BORDER | WS_VSCROLL,
                "Android ListView / RecyclerView container.",
            )),
            ViewKind::ProgressBar => Some((
                "STATIC",
                WS_CHILD | WS_VISIBLE | SS_CENTER | SS_CENTERIMAGE,
                "",
            )),
            ViewKind::Container { .. } => None,
        };

        if let Some((cls, style, tip)) = class_and_style {
            let txt = if !node.text.is_empty() {
                node.text.clone()
            } else if !node.hint.is_empty() {
                node.hint.clone()
            } else if matches!(node.kind, ViewKind::ProgressBar) {
                "[Loading...]".to_string()
            } else {
                String::new()
            };
            let wcls = wide(cls);
            let wtxt = wide(&txt);
            let ctrl = CreateWindowExW(
                0,
                wcls.as_ptr(),
                wtxt.as_ptr(),
                style,
                node.rect.x,
                node.rect.y,
                node.rect.w.max(20),
                node.rect.h.max(20),
                hwnd,
                node.control_id as usize as Hmenu,
                inst,
                ptr::null_mut(),
            );
            if !ctrl.is_null() {
                SendMessageW(ctrl, WM_SETFONT, font as usize, 1);
                if !tip.is_empty() {
                    add_tooltip(tooltip, hwnd, ctrl, inst, tip);
                }
                controls.insert(node.control_id, ctrl);
                labels.insert(node.control_id, txt);
            }
        }

        for child in &node.children {
            create_controls(hwnd, inst, child, font, tooltip, controls, labels);
        }
    }

    unsafe fn reflow(hwnd: Hwnd, state: &mut AppState) {
        let mut r = WinRect {
            left: 0,
            top: 0,
            right: 440,
            bottom: 760,
        };
        GetClientRect(hwnd, &mut r);
        let cw = (r.right - r.left).max(240);
        let ch = (r.bottom - r.top).max(280);

        let bar_h = 40;
        let status_h = 28;
        if !state.back_btn.is_null() {
            MoveWindow(state.back_btn, 10, 7, 84, 28, 1);
        }
        if !state.status_bar.is_null() {
            MoveWindow(state.status_bar, 10, ch - status_h + 2, cw - 20, status_h - 6, 1);
        }

        compute_layout(
            &mut state.root,
            Rect {
                x: 10,
                y: bar_h + 4,
                w: cw - 20,
                h: (ch - bar_h - status_h - 10).max(80),
            },
        );

        fn move_all(node: &ViewNode, controls: &HashMap<u16, Hwnd>) {
            if let Some(&ctrl) = controls.get(&node.control_id) {
                unsafe {
                    MoveWindow(
                        ctrl,
                        node.rect.x,
                        node.rect.y,
                        node.rect.w.max(20),
                        node.rect.h.max(20),
                        1,
                    );
                }
            }
            for c in &node.children {
                move_all(c, controls);
            }
        }
        move_all(&state.root, &state.controls);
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
                mmi.pt_min_track_size.x = 340;
                mmi.pt_min_track_size.y = 440;
                0
            }
            WM_SIZE => {
                let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
                if !p.is_null() {
                    reflow(hwnd, &mut *p);
                }
                0
            }
            WM_CTLCOLORSTATIC => {
                let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
                if !p.is_null() {
                    let st = &*p;
                    SetBkMode(wp as Hdc, TRANSPARENT);
                    SetTextColor(wp as Hdc, COL_TEXT);
                    return st.br_bg as Lresult;
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
                let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
                if !p.is_null() {
                    let st = &*p;
                    SetBkColor(wp as Hdc, COL_SURFACE);
                    SetTextColor(wp as Hdc, COL_TEXT);
                    return st.br_surface as Lresult;
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_DRAWITEM => {
                let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
                if !p.is_null() {
                    let st = &*p;
                    let dis = &*(lp as *const DrawItemStruct);
                    if dis.ctl_id == ID_BACK_BTN as u32 {
                        draw_modern_button(dis, "← Back", BtnVariant::Secondary, st.font_bold);
                        return 1;
                    }
                }
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_COMMAND => {
                let id = (wp & 0xFFFF) as u16;
                let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
                if !p.is_null() {
                    let st = &*p;
                    let status_msg = if id == ID_BACK_BTN {
                        format!("Back pressed  •  {}", st.title_info)
                    } else if let Some(lbl) = st.labels.get(&id) {
                        format!("Clicked [{id}]: {lbl}")
                    } else {
                        format!("Event from control {id}")
                    };
                    if !st.status_bar.is_null() {
                        let wmsg = wide(&status_msg);
                        SetWindowTextW(st.status_bar, wmsg.as_ptr());
                    }
                }
                0
            }
            WM_KEYDOWN => {
                if wp == VK_ESCAPE {
                    let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
                    if !p.is_null() {
                        let st = &*p;
                        if !st.status_bar.is_null() {
                            let wmsg = wide(&format!("Back (Esc)  •  {}", st.title_info));
                            SetWindowTextW(st.status_bar, wmsg.as_ptr());
                        }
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

    pub fn run_window(title: &str, status_info: &str, mut root: ViewNode) -> Result<(), String> {
        unsafe {
            let inst = GetModuleHandleW(ptr::null());
            let br_bg = CreateSolidBrush(COL_BG);
            let br_surface = CreateSolidBrush(COL_SURFACE);

            let cls_name = wide("APVM_Modern_Host");
            let wc = WndClassExW {
                cb_size: std::mem::size_of::<WndClassExW>() as u32,
                style: 0,
                lpfn_wnd_proc: Some(wnd_proc),
                cb_cls_extra: 0,
                cb_wnd_extra: 0,
                h_instance: inst,
                h_icon: ptr::null_mut(),
                h_cursor: LoadCursorW(ptr::null_mut(), IDC_ARROW as *const u16),
                hbr_background: br_bg,
                lpsz_menu_name: ptr::null(),
                lpsz_class_name: cls_name.as_ptr(),
                h_icon_sm: ptr::null_mut(),
            };
            RegisterClassExW(&wc);

            compute_layout(
                &mut root,
                Rect {
                    x: 10,
                    y: 44,
                    w: 404,
                    h: 660,
                },
            );

            let face = wide("Segoe UI");
            let font_body = CreateFontW(-13, 0, 0, 0, 400, 0, 0, 0, 0, 0, 0, 0, 0, face.as_ptr());
            let font_bold = CreateFontW(-13, 0, 0, 0, 600, 0, 0, 0, 0, 0, 0, 0, 0, face.as_ptr());

            let mut state = Box::new(AppState {
                root,
                controls: HashMap::new(),
                labels: HashMap::new(),
                back_btn: ptr::null_mut(),
                status_bar: ptr::null_mut(),
                font_bold,
                br_bg,
                br_surface,
                title_info: status_info.to_string(),
            });

            let wtitle = wide(title);
            let hwnd = CreateWindowExW(
                0,
                cls_name.as_ptr(),
                wtitle.as_ptr(),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                440,
                760,
                ptr::null_mut(),
                ptr::null_mut(),
                inst,
                (&mut *state as *mut AppState) as *mut c_void,
            );
            if hwnd.is_null() {
                DeleteObject(font_body);
                DeleteObject(font_bold);
                DeleteObject(br_bg);
                DeleteObject(br_surface);
                return Err("CreateWindowExW failed".to_string());
            }

            enable_dark_titlebar(hwnd);
            let tooltip = create_tooltip_window(hwnd, inst);

            let wbtn = wide("BUTTON");
            let wback = wide("← Back");
            state.back_btn = CreateWindowExW(
                0,
                wbtn.as_ptr(),
                wback.as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW,
                10,
                7,
                84,
                28,
                hwnd,
                ID_BACK_BTN as usize as Hmenu,
                inst,
                ptr::null_mut(),
            );
            add_tooltip(
                tooltip,
                hwnd,
                state.back_btn,
                inst,
                "Trigger Android Back navigation (shortcut: Esc).",
            );

            let wstat = wide("STATIC");
            let wstxt = wide(status_info);
            state.status_bar = CreateWindowExW(
                0,
                wstat.as_ptr(),
                wstxt.as_ptr(),
                WS_CHILD | WS_VISIBLE | SS_LEFT | SS_CENTERIMAGE,
                10,
                700,
                404,
                22,
                hwnd,
                ID_STATUS as usize as Hmenu,
                inst,
                ptr::null_mut(),
            );
            SendMessageW(state.status_bar, WM_SETFONT, font_body as usize, 1);

            let root_clone = state.root.clone();
            create_controls(
                hwnd,
                inst,
                &root_clone,
                font_body,
                tooltip,
                &mut state.controls,
                &mut state.labels,
            );
            reflow(hwnd, &mut state);

            ShowWindow(hwnd, SW_SHOW);
            UpdateWindow(hwnd);

            let mut msg = std::mem::zeroed::<Msg>();
            while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            DeleteObject(font_body);
            DeleteObject(font_bold);
            DeleteObject(br_bg);
            DeleteObject(br_surface);
            Ok(())
        }
    }
}

/// Opens a modern dark flat Win32 window displaying an inflated Android layout `ViewNode` tree.
pub fn run_native_window(title: &str, status_info: &str, root: ViewNode) -> Result<(), String> {
    #[cfg(windows)]
    {
        imp::run_window(title, status_info, root)
    }
    #[cfg(not(windows))]
    {
        let _ = (title, status_info, root);
        Err("Win32 UI host is Windows-only".to_string())
    }
}
