//! Shared pure Win32 FFI bindings, modern dark palette, rounded buttons, and native tooltips.
//! Deduplicates Win32 declarations across `library.rs` and `win32.rs` with zero external crates.

#![cfg(windows)]
#![allow(dead_code)]

use std::ffi::c_void;
use std::ptr;

pub type Hwnd = *mut c_void;
pub type Hinstance = *mut c_void;
pub type Hmenu = *mut c_void;
pub type Hfont = *mut c_void;
pub type Hbrush = *mut c_void;
pub type Hpen = *mut c_void;
pub type Hdc = *mut c_void;
pub type Hcursor = *mut c_void;
pub type Hicon = *mut c_void;
pub type Hdrop = *mut c_void;
pub type Lresult = isize;
pub type Wparam = usize;
pub type Lparam = isize;
pub type WndProc = Option<unsafe extern "system" fn(Hwnd, u32, Wparam, Lparam) -> Lresult>;

// Window styles
pub const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;
pub const WS_VISIBLE: u32 = 0x1000_0000;
pub const WS_CHILD: u32 = 0x4000_0000;
pub const WS_BORDER: u32 = 0x0080_0000;
pub const WS_VSCROLL: u32 = 0x0020_0000;
pub const WS_TABSTOP: u32 = 0x0001_0000;
pub const WS_POPUP: u32 = 0x8000_0000;
pub const WS_EX_CLIENTEDGE: u32 = 0x0000_0200;

// Control styles
pub const BS_PUSHBUTTON: u32 = 0x0000_0000;
pub const BS_AUTOCHECKBOX: u32 = 0x0000_0003;
pub const BS_OWNERDRAW: u32 = 0x0000_000B;
pub const ES_AUTOHSCROLL: u32 = 0x0000_0080;
pub const ES_MULTILINE: u32 = 0x0000_0004;
pub const ES_READONLY: u32 = 0x0000_0800;
pub const ES_AUTOVSCROLL: u32 = 0x0000_0040;
pub const SS_LEFT: u32 = 0x0000_0000;
pub const SS_CENTER: u32 = 0x0000_0001;
pub const SS_CENTERIMAGE: u32 = 0x0000_0200;
pub const SS_OWNERDRAW: u32 = 0x0000_000D;
pub const LBS_NOTIFY: u32 = 0x0001;
pub const LBS_OWNERDRAWFIXED: u32 = 0x0010;
pub const LBS_HASSTRINGS: u32 = 0x0040;
pub const LBS_NOINTEGRALHEIGHT: u32 = 0x0100;

// Messages
pub const WM_CREATE: u32 = 0x0001;
pub const WM_DESTROY: u32 = 0x0002;
pub const WM_SIZE: u32 = 0x0005;
pub const WM_GETMINMAXINFO: u32 = 0x0024;
pub const WM_DRAWITEM: u32 = 0x002B;
pub const WM_SETFONT: u32 = 0x0030;
pub const WM_COMMAND: u32 = 0x0111;
pub const WM_TIMER: u32 = 0x0113;
pub const WM_KEYDOWN: u32 = 0x0100;
pub const WM_CTLCOLOREDIT: u32 = 0x0133;
pub const WM_CTLCOLORLISTBOX: u32 = 0x0134;
pub const WM_CTLCOLORBTN: u32 = 0x0135;
pub const WM_CTLCOLORSTATIC: u32 = 0x0138;
pub const WM_DROPFILES: u32 = 0x0233;
pub const WM_MOUSEMOVE: u32 = 0x0200;
pub const WM_MOUSELEAVE: u32 = 0x02A3;
pub const WM_USER: u32 = 0x0400;
pub const WM_APP: u32 = 0x8000;
pub const WM_SETICON: u32 = 0x0080;

pub const EN_CHANGE: usize = 0x0300;
pub const EM_SETCUEBANNER: u32 = 0x1501;
pub const EM_SETSEL: u32 = 0x00B1;
pub const EM_REPLACESEL: u32 = 0x00C2;
pub const EM_SCROLLCARET: u32 = 0x00B7;

pub const VK_RETURN: usize = 0x0D;
pub const VK_ESCAPE: usize = 0x1B;
pub const VK_DELETE: usize = 0x2E;
pub const VK_F5: usize = 0x74;
pub const VK_CONTROL: i32 = 0x11;
pub const VK_F: i32 = 0x46;
pub const VK_O: i32 = 0x4F;

pub const IMAGE_ICON: u32 = 1;
pub const LR_LOADFROMFILE: u32 = 0x0010;
pub const DI_NORMAL: u32 = 0x0003;
pub const TME_LEAVE: u32 = 0x0000_0002;

pub const LB_ADDSTRING: u32 = 0x0180;
pub const LB_RESETCONTENT: u32 = 0x0184;
pub const LB_SETCURSEL: u32 = 0x0186;
pub const LB_GETCURSEL: u32 = 0x0188;
pub const LB_SETITEMHEIGHT: u32 = 0x01A0;
pub const LBN_DBLCLK: usize = 2;


pub const SW_HIDE: i32 = 0;
pub const SW_SHOW: i32 = 5;
pub const IDC_ARROW: usize = 32512;
pub const CW_USEDEFAULT: i32 = 0x8000_0000u32 as i32;
pub const GWLP_USERDATA: i32 = -21;

pub const ODS_SELECTED: u32 = 0x0001;
pub const ODS_FOCUS: u32 = 0x0010;
pub const TRANSPARENT: i32 = 1;
pub const DT_CENTER: u32 = 0x0001;
pub const DT_LEFT: u32 = 0x0000;
pub const DT_VCENTER: u32 = 0x0004;
pub const DT_SINGLELINE: u32 = 0x0020;
pub const DT_END_ELLIPSIS: u32 = 0x8000;
pub const PS_SOLID: i32 = 0;

// Tooltip constants
pub const TTS_ALWAYSTIP: u32 = 0x01;
pub const TTS_NOPREFIX: u32 = 0x02;
pub const TTF_IDISHWND: u32 = 0x0001;
pub const TTF_SUBCLASS: u32 = 0x0010;
pub const TTM_ADDTOOLW: u32 = WM_USER + 50;
pub const TTM_SETMAXTIPWIDTH: u32 = WM_USER + 24;
pub const TTM_SETDELAYTIME: u32 = WM_USER + 3;
pub const TTDT_AUTOPOP: usize = 2;
pub const TTDT_INITIAL: usize = 3;
pub const ICC_BAR_CLASSES: u32 = 0x0000_0004;
pub const ICC_TAB_CLASSES: u32 = 0x0000_0008;

// Dialog / MessageBox
pub const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;
pub const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
pub const MB_OK: u32 = 0x0000_0000;
pub const MB_YESNO: u32 = 0x0000_0004;
pub const MB_YESNOCANCEL: u32 = 0x0000_0003;
pub const MB_ICONINFORMATION: u32 = 0x0000_0040;
pub const MB_ICONQUESTION: u32 = 0x0000_0020;
pub const MB_ICONWARNING: u32 = 0x0000_0030;
pub const IDCANCEL: i32 = 2;
pub const IDYES: i32 = 6;
pub const IDNO: i32 = 7;

// Modern Dark Slate Color Palette (Windows COLORREF = 0x00BBGGRR)
pub const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

pub const COL_BG: u32 = rgb(17, 19, 24);         // #111318 window background
pub const COL_SURFACE: u32 = rgb(26, 29, 36);    // #1A1D24 card/list surface
pub const COL_SURFACE_ALT: u32 = rgb(34, 38, 48);// #222630 selected row
pub const COL_BORDER: u32 = rgb(45, 50, 62);     // #2D323E hairline border
pub const COL_TEXT: u32 = rgb(243, 244, 246);    // #F3F4F6 primary text
pub const COL_MUTED: u32 = rgb(156, 163, 175);   // #9CA3AF muted text
pub const COL_PRIMARY: u32 = rgb(37, 99, 235);   // #2563EB accent blue
pub const COL_PRIMARY_DN: u32 = rgb(29, 78, 216);// #1D4ED8 pressed blue
pub const COL_BTN: u32 = rgb(38, 42, 52);        // #262A34 secondary button
pub const COL_BTN_DN: u32 = rgb(51, 56, 70);     // #333846 pressed secondary
pub const COL_DANGER: u32 = rgb(56, 28, 34);     // #381C22 muted danger
pub const COL_DANGER_BDR: u32 = rgb(153, 27, 27);// #991B1B danger border
pub const COL_DANGER_DN: u32 = rgb(127, 29, 29); // #7F1D1D pressed danger
pub const COL_TIER_A: u32 = rgb(16, 185, 129);   // #10B981 emerald
pub const COL_TIER_B: u32 = rgb(6, 182, 212);    // #06B6D4 cyan
pub const COL_TIER_C: u32 = rgb(245, 158, 11);   // #F59E0B amber
pub const COL_TIER_D: u32 = rgb(239, 68, 68);    // #EF4444 rose

#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub is_dark: bool,
    pub bg: u32,
    pub surface: u32,
    pub surface_alt: u32,
    pub border: u32,
    pub text: u32,
    pub muted: u32,
    pub primary: u32,
    pub primary_hov: u32,
    pub primary_dn: u32,
    pub btn: u32,
    pub btn_hov: u32,
    pub btn_dn: u32,
    pub danger: u32,
    pub danger_hov: u32,
    pub danger_bdr: u32,
    pub danger_dn: u32,
    pub danger_txt: u32,
}

pub const THEME_DARK: ThemePalette = ThemePalette {
    is_dark: true,
    bg: rgb(17, 19, 24),
    surface: rgb(26, 29, 36),
    surface_alt: rgb(36, 42, 54),
    border: rgb(48, 54, 68),
    text: rgb(243, 244, 246),
    muted: rgb(156, 163, 175),
    primary: rgb(37, 99, 235),
    primary_hov: rgb(59, 130, 246),
    primary_dn: rgb(29, 78, 216),
    btn: rgb(38, 42, 52),
    btn_hov: rgb(52, 58, 72),
    btn_dn: rgb(62, 69, 86),
    danger: rgb(56, 28, 34),
    danger_hov: rgb(88, 30, 38),
    danger_bdr: rgb(153, 27, 27),
    danger_dn: rgb(127, 29, 29),
    danger_txt: rgb(254, 202, 202),
};

pub const THEME_LIGHT: ThemePalette = ThemePalette {
    is_dark: false,
    bg: rgb(244, 246, 250),
    surface: rgb(255, 255, 255),
    surface_alt: rgb(224, 236, 255),
    border: rgb(209, 215, 224),
    text: rgb(17, 24, 39),
    muted: rgb(90, 99, 115),
    primary: rgb(37, 99, 235),
    primary_hov: rgb(59, 130, 246),
    primary_dn: rgb(29, 78, 216),
    btn: rgb(232, 236, 243),
    btn_hov: rgb(216, 222, 232),
    btn_dn: rgb(199, 207, 221),
    danger: rgb(254, 226, 226),
    danger_hov: rgb(252, 202, 202),
    danger_bdr: rgb(220, 38, 38),
    danger_dn: rgb(248, 113, 113),
    danger_txt: rgb(153, 27, 27),
};

pub const THEME_MIDNIGHT: ThemePalette = ThemePalette {
    is_dark: true,
    bg: rgb(10, 15, 28),
    surface: rgb(16, 24, 43),
    surface_alt: rgb(24, 38, 66),
    border: rgb(38, 56, 92),
    text: rgb(236, 242, 255),
    muted: rgb(142, 160, 196),
    primary: rgb(56, 189, 248),
    primary_hov: rgb(14, 165, 233),
    primary_dn: rgb(2, 132, 199),
    btn: rgb(24, 35, 60),
    btn_hov: rgb(34, 50, 84),
    btn_dn: rgb(44, 64, 106),
    danger: rgb(64, 24, 36),
    danger_hov: rgb(96, 30, 44),
    danger_bdr: rgb(190, 24, 93),
    danger_dn: rgb(136, 19, 55),
    danger_txt: rgb(255, 205, 218),
};

pub const THEME_HIGH_CONTRAST: ThemePalette = ThemePalette {
    is_dark: true,
    bg: rgb(0, 0, 0),
    surface: rgb(12, 12, 14),
    surface_alt: rgb(0, 56, 112),
    border: rgb(140, 140, 160),
    text: rgb(255, 255, 255),
    muted: rgb(212, 212, 220),
    primary: rgb(0, 122, 255),
    primary_hov: rgb(50, 150, 255),
    primary_dn: rgb(0, 90, 200),
    btn: rgb(28, 28, 32),
    btn_hov: rgb(56, 56, 64),
    btn_dn: rgb(80, 80, 92),
    danger: rgb(90, 0, 0),
    danger_hov: rgb(140, 0, 0),
    danger_bdr: rgb(255, 80, 80),
    danger_dn: rgb(180, 0, 0),
    danger_txt: rgb(255, 255, 255),
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BtnVariant {
    Primary,
    Secondary,
    Danger,
}

#[repr(C)]
pub struct WndClassExW {
    pub cb_size: u32,
    pub style: u32,
    pub lpfn_wnd_proc: WndProc,
    pub cb_cls_extra: i32,
    pub cb_wnd_extra: i32,
    pub h_instance: Hinstance,
    pub h_icon: Hicon,
    pub h_cursor: Hcursor,
    pub hbr_background: Hbrush,
    pub lpsz_menu_name: *const u16,
    pub lpsz_class_name: *const u16,
    pub h_icon_sm: Hicon,
}

#[repr(C)]
pub struct Msg {
    pub hwnd: Hwnd,
    pub message: u32,
    pub w_param: Wparam,
    pub l_param: Lparam,
    pub time: u32,
    pub pt_x: i32,
    pub pt_y: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct WinRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[repr(C)]
pub struct DrawItemStruct {
    pub ctl_type: u32,
    pub ctl_id: u32,
    pub item_id: u32,
    pub item_action: u32,
    pub item_state: u32,
    pub hwnd_item: Hwnd,
    pub h_dc: Hdc,
    pub rc_item: WinRect,
    pub item_data: usize,
}

#[repr(C)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[repr(C)]
pub struct MinMaxInfo {
    pub pt_reserved: Point,
    pub pt_max_size: Point,
    pub pt_max_position: Point,
    pub pt_min_track_size: Point,
    pub pt_max_track_size: Point,
}

#[repr(C)]
pub struct InitCommonControlsEx {
    pub dw_size: u32,
    pub dw_icc: u32,
}

#[repr(C)]
pub struct ToolInfoW {
    pub cb_size: u32,
    pub u_flags: u32,
    pub hwnd: Hwnd,
    pub u_id: usize,
    pub rect: WinRect,
    pub hinst: Hinstance,
    pub lpsz_text: *const u16,
    pub l_param: Lparam,
    pub lp_reserved: *mut c_void,
}

#[repr(C)]
pub struct MemoryStatusEx {
    pub dw_length: u32,
    pub dw_memory_load: u32,
    pub ull_total_phys: u64,
    pub ull_avail_phys: u64,
    pub ull_total_page_file: u64,
    pub ull_avail_page_file: u64,
    pub ull_total_virtual: u64,
    pub ull_avail_virtual: u64,
    pub ull_avail_extended_virtual: u64,
}

#[repr(C)]
pub struct OpenFileNameW {
    pub l_struct_size: u32,
    pub hwnd_owner: Hwnd,
    pub h_instance: Hinstance,
    pub lpstr_filter: *const u16,
    pub lpstr_custom_filter: *mut u16,
    pub n_max_cust_filter: u32,
    pub n_filter_index: u32,
    pub lpstr_file: *mut u16,
    pub n_max_file: u32,
    pub lpstr_file_title: *mut u16,
    pub n_max_file_title: u32,
    pub lpstr_initial_dir: *const u16,
    pub lpstr_title: *const u16,
    pub flags: u32,
    pub n_file_offset: u16,
    pub n_file_extension: u16,
    pub lpstr_def_ext: *const u16,
    pub l_cust_data: Lparam,
    pub lpfn_hook: *mut c_void,
    pub lp_template_name: *const u16,
    pub pv_reserved: *mut c_void,
    pub dw_reserved: u32,
    pub flags_ex: u32,
}

#[repr(C)]
pub struct TrackMouseEventStruct {
    pub cb_size: u32,
    pub dw_flags: u32,
    pub hwnd_track: Hwnd,
    pub dw_hover_time: u32,
}

#[link(name = "advapi32")]
extern "system" {
    fn RegGetValueW(
        hkey: isize,
        subkey: *const u16,
        value: *const u16,
        flags: u32,
        ptype: *mut u32,
        pvdata: *mut c_void,
        pcbdata: *mut u32,
    ) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    pub fn GetModuleHandleW(name: *const u16) -> Hinstance;
    pub fn GlobalMemoryStatusEx(buf: *mut MemoryStatusEx) -> i32;
    fn LoadLibraryA(name: *const i8) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const i8) -> *mut c_void;
}

#[link(name = "gdi32")]
extern "system" {
    pub fn CreateFontW(
        h: i32,
        w: i32,
        esc: i32,
        ori: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strike: u32,
        charset: u32,
        out_prec: u32,
        clip_prec: u32,
        quality: u32,
        pitch: u32,
        face: *const u16,
    ) -> Hfont;
    pub fn CreateSolidBrush(color: u32) -> Hbrush;
    pub fn CreatePen(style: i32, width: i32, color: u32) -> Hpen;
    pub fn SelectObject(hdc: Hdc, obj: *mut c_void) -> *mut c_void;
    pub fn RoundRect(hdc: Hdc, l: i32, t: i32, r: i32, b: i32, w: i32, h: i32) -> i32;
    pub fn SetBkMode(hdc: Hdc, mode: i32) -> i32;
    pub fn SetBkColor(hdc: Hdc, color: u32) -> u32;
    pub fn SetTextColor(hdc: Hdc, color: u32) -> u32;
    pub fn DeleteObject(obj: *mut c_void) -> i32;
}

#[link(name = "shell32")]
extern "system" {
    pub fn DragAcceptFiles(hwnd: Hwnd, accept: i32);
    pub fn DragQueryFileW(hdrop: Hdrop, idx: u32, file: *mut u16, size: u32) -> u32;
    pub fn DragFinish(hdrop: Hdrop);
}

#[link(name = "comdlg32")]
extern "system" {
    pub fn GetOpenFileNameW(ofn: *mut OpenFileNameW) -> i32;
    pub fn GetSaveFileNameW(ofn: *mut OpenFileNameW) -> i32;
}

#[link(name = "comctl32")]
extern "system" {
    pub fn InitCommonControlsEx(picce: *const InitCommonControlsEx) -> i32;
    pub fn SetWindowSubclass(
        hwnd: Hwnd,
        pfn: unsafe extern "system" fn(Hwnd, u32, Wparam, Lparam, usize, usize) -> Lresult,
        id: usize,
        ref_data: usize,
    ) -> i32;
    pub fn DefSubclassProc(hwnd: Hwnd, msg: u32, wp: Wparam, lp: Lparam) -> Lresult;
}

#[link(name = "dwmapi")]
extern "system" {
    fn DwmSetWindowAttribute(hwnd: Hwnd, attr: u32, val: *const c_void, cb: u32) -> i32;
}

#[link(name = "user32")]
extern "system" {
    pub fn RegisterClassExW(wc: *const WndClassExW) -> u16;
    pub fn CreateWindowExW(
        ex_style: u32,
        class_name: *const u16,
        window_name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: Hwnd,
        menu: Hmenu,
        instance: Hinstance,
        param: *mut c_void,
    ) -> Hwnd;
    pub fn ShowWindow(hwnd: Hwnd, cmd: i32) -> i32;
    pub fn UpdateWindow(hwnd: Hwnd) -> i32;
    pub fn GetMessageW(msg: *mut Msg, hwnd: Hwnd, min: u32, max: u32) -> i32;
    pub fn TranslateMessage(msg: *const Msg) -> i32;
    pub fn DispatchMessageW(msg: *const Msg) -> Lresult;
    pub fn DefWindowProcW(hwnd: Hwnd, msg: u32, wp: Wparam, lp: Lparam) -> Lresult;
    pub fn PostQuitMessage(code: i32);
    pub fn LoadCursorW(inst: Hinstance, name: *const u16) -> Hcursor;
    pub fn GetClientRect(hwnd: Hwnd, rect: *mut WinRect) -> i32;
    pub fn MoveWindow(hwnd: Hwnd, x: i32, y: i32, w: i32, h: i32, repaint: i32) -> i32;
    pub fn SetWindowTextW(hwnd: Hwnd, text: *const u16) -> i32;
    pub fn SendMessageW(hwnd: Hwnd, msg: u32, wp: Wparam, lp: Lparam) -> Lresult;
    pub fn PostMessageW(hwnd: Hwnd, msg: u32, wp: Wparam, lp: Lparam) -> i32;
    pub fn EnableWindow(hwnd: Hwnd, enable: i32) -> i32;
    pub fn SetWindowLongPtrW(hwnd: Hwnd, idx: i32, val: isize) -> isize;
    pub fn GetWindowLongPtrW(hwnd: Hwnd, idx: i32) -> isize;
    pub fn SetTimer(hwnd: Hwnd, id: usize, elapse_ms: u32, cb: *mut c_void) -> usize;
    pub fn KillTimer(hwnd: Hwnd, id: usize) -> i32;
    pub fn FillRect(hdc: Hdc, rc: *const WinRect, brush: Hbrush) -> i32;
    pub fn DrawTextW(hdc: Hdc, text: *const u16, count: i32, rc: *mut WinRect, fmt: u32) -> i32;
    pub fn MessageBoxW(hwnd: Hwnd, text: *const u16, caption: *const u16, utype: u32) -> i32;
    pub fn LoadImageW(
        hinst: Hinstance,
        name: *const u16,
        utype: u32,
        cx: i32,
        cy: i32,
        load: u32,
    ) -> Hicon;
    pub fn DrawIconEx(
        hdc: Hdc,
        x: i32,
        y: i32,
        hicon: Hicon,
        cx: i32,
        cy: i32,
        step: u32,
        brush: Hbrush,
        flags: u32,
    ) -> i32;
    pub fn DestroyIcon(hicon: Hicon) -> i32;
    pub fn CreateBitmap(w: i32, h: i32, planes: u32, bpp: u32, bits: *const c_void) -> *mut c_void;
    pub fn CreateIconIndirect(piconinfo: *const IconInfo) -> Hicon;
    pub fn InvalidateRect(hwnd: Hwnd, rc: *const WinRect, erase: i32) -> i32;
    pub fn RedrawWindow(hwnd: Hwnd, rc: *const WinRect, rgn: *mut c_void, flags: u32) -> i32;
    pub fn SetFocus(hwnd: Hwnd) -> Hwnd;
    pub fn GetKeyState(vk: i32) -> i16;
    pub fn TrackMouseEvent(tme: *mut TrackMouseEventStruct) -> i32;
    pub fn GetWindowTextW(hwnd: Hwnd, buf: *mut u16, max: i32) -> i32;
    pub fn GetWindowTextLengthW(hwnd: Hwnd) -> i32;
    pub fn GetDlgCtrlID(hwnd: Hwnd) -> i32;
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Requests Windows 10/11 dark/light immersive title bar.
pub unsafe fn set_titlebar_theme(hwnd: Hwnd, dark: bool) {
    let val: i32 = if dark { 1 } else { 0 };
    let _ = DwmSetWindowAttribute(hwnd, 20, (&val as *const i32) as *const c_void, 4);
    let _ = DwmSetWindowAttribute(hwnd, 19, (&val as *const i32) as *const c_void, 4);
}

pub unsafe fn enable_dark_titlebar(hwnd: Hwnd) {
    set_titlebar_theme(hwnd, true);
}

/// Reads Windows `AppsUseLightTheme` (defaults to dark mode if unavailable).
pub fn system_prefers_dark() -> bool {
    const HKEY_CURRENT_USER: isize = 0x8000_0001u32 as isize;
    const RRF_RT_REG_DWORD: u32 = 0x0000_0010;
    let subkey = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let value = wide("AppsUseLightTheme");
    let mut data: u32 = 0;
    let mut size: u32 = 4;
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_DWORD,
            ptr::null_mut(),
            (&mut data as *mut u32) as *mut c_void,
            &mut size,
        )
    };
    if rc == 0 {
        data == 0
    } else {
        true
    }
}

/// Enables Per-Monitor V2 DPI awareness dynamically on Win10 1703+ / Win11.
pub fn enable_dpi_awareness() {
    use std::ffi::CString;
    type SetDpiCtxFn = unsafe extern "system" fn(isize) -> i32;
    const DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2: isize = -4;
    unsafe {
        let dll = CString::new("user32.dll").unwrap();
        let h = LoadLibraryA(dll.as_ptr());
        if !h.is_null() {
            let sym = CString::new("SetProcessDpiAwarenessContext").unwrap();
            let fp = GetProcAddress(h, sym.as_ptr());
            if !fp.is_null() {
                let f: SetDpiCtxFn = std::mem::transmute_copy(&fp);
                let _ = f(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            }
        }
    }
}

/// Renders a crisp modern rounded flat button on `WM_DRAWITEM` with theme + hover support.
pub unsafe fn draw_modern_button_themed(
    dis: &DrawItemStruct,
    text: &str,
    variant: BtnVariant,
    font: Hfont,
    theme: &ThemePalette,
    hovered: bool,
) {
    let pressed = (dis.item_state & ODS_SELECTED) != 0;
    let focused = (dis.item_state & ODS_FOCUS) != 0;

    let (fill_col, border_col, txt_col) = match variant {
        BtnVariant::Primary => (
            if pressed {
                theme.primary_dn
            } else if hovered {
                theme.primary_hov
            } else {
                theme.primary
            },
            if focused { theme.text } else { theme.primary },
            rgb(255, 255, 255),
        ),
        BtnVariant::Danger => (
            if pressed {
                theme.danger_dn
            } else if hovered {
                theme.danger_hov
            } else {
                theme.danger
            },
            if focused { theme.text } else { theme.danger_bdr },
            theme.danger_txt,
        ),
        BtnVariant::Secondary => (
            if pressed {
                theme.btn_dn
            } else if hovered {
                theme.btn_hov
            } else {
                theme.btn
            },
            if focused { theme.primary } else { theme.border },
            theme.text,
        ),
    };

    let bg_brush = CreateSolidBrush(theme.bg);
    FillRect(dis.h_dc, &dis.rc_item, bg_brush);
    DeleteObject(bg_brush);

    let brush = CreateSolidBrush(fill_col);
    let pen = CreatePen(PS_SOLID, 1, border_col);
    let old_b = SelectObject(dis.h_dc, brush);
    let old_p = SelectObject(dis.h_dc, pen);
    let old_f = SelectObject(dis.h_dc, font);

    RoundRect(
        dis.h_dc,
        dis.rc_item.left,
        dis.rc_item.top,
        dis.rc_item.right,
        dis.rc_item.bottom,
        8,
        8,
    );

    SetBkMode(dis.h_dc, TRANSPARENT);
    SetTextColor(dis.h_dc, txt_col);
    let mut rc = dis.rc_item;
    let wtxt = wide(text);
    DrawTextW(
        dis.h_dc,
        wtxt.as_ptr(),
        -1,
        &mut rc,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
    );

    SelectObject(dis.h_dc, old_f);
    SelectObject(dis.h_dc, old_p);
    SelectObject(dis.h_dc, old_b);
    DeleteObject(pen);
    DeleteObject(brush);
}

/// Shows a native Yes/No confirmation dialog (returns true if user clicked Yes).
pub fn show_confirm(title: &str, body: &str) -> bool {
    unsafe {
        let wt = wide(title);
        let wb = wide(body);
        MessageBoxW(ptr::null_mut(), wb.as_ptr(), wt.as_ptr(), MB_YESNO | MB_ICONQUESTION) == IDYES
    }
}

/// Initializes native tooltip common controls and returns a tooltip HWND attached to `owner`.
pub unsafe fn create_tooltip_window(owner: Hwnd, inst: Hinstance) -> Hwnd {
    let icc = InitCommonControlsEx {
        dw_size: std::mem::size_of::<InitCommonControlsEx>() as u32,
        dw_icc: ICC_BAR_CLASSES | ICC_TAB_CLASSES,
    };
    InitCommonControlsEx(&icc);
    let cls = wide("tooltips_class32");
    let tip = CreateWindowExW(
        0,
        cls.as_ptr(),
        ptr::null(),
        WS_POPUP | TTS_ALWAYSTIP | TTS_NOPREFIX,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        owner,
        ptr::null_mut(),
        inst,
        ptr::null_mut(),
    );
    if !tip.is_null() {
        SendMessageW(tip, TTM_SETMAXTIPWIDTH, 0, 360);
        SendMessageW(tip, TTM_SETDELAYTIME, TTDT_INITIAL, 300);
        SendMessageW(tip, TTM_SETDELAYTIME, TTDT_AUTOPOP, 15000);
    }
    tip
}

/// Binds a wrapped hover tooltip string to any child control HWND.
pub unsafe fn add_tooltip(tip_hwnd: Hwnd, owner: Hwnd, ctrl: Hwnd, inst: Hinstance, text: &str) {
    if tip_hwnd.is_null() || ctrl.is_null() {
        return;
    }
    let wtxt = wide(text);
    let ti = ToolInfoW {
        cb_size: std::mem::size_of::<ToolInfoW>() as u32,
        u_flags: TTF_IDISHWND | TTF_SUBCLASS,
        hwnd: owner,
        u_id: ctrl as usize,
        rect: WinRect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        },
        hinst: inst,
        lpsz_text: wtxt.as_ptr(),
        l_param: 0,
        lp_reserved: ptr::null_mut(),
    };
    SendMessageW(tip_hwnd, TTM_ADDTOOLW, 0, (&ti as *const ToolInfoW) as isize);
}

/// Renders a crisp modern rounded flat button on `WM_DRAWITEM` using default dark theme.
pub unsafe fn draw_modern_button(dis: &DrawItemStruct, text: &str, variant: BtnVariant, font: Hfont) {
    draw_modern_button_themed(dis, text, variant, font, &THEME_DARK, false);
}

/// Shows a Yes/No/Cancel dialog (`Some(true)` = Yes, `Some(false)` = No, `None` = Cancel).
pub fn show_yes_no_cancel(title: &str, body: &str) -> Option<bool> {
    unsafe {
        let wt = wide(title);
        let wb = wide(body);
        match MessageBoxW(
            ptr::null_mut(),
            wb.as_ptr(),
            wt.as_ptr(),
            MB_YESNOCANCEL | MB_ICONQUESTION,
        ) {
            IDYES => Some(true),
            IDNO => Some(false),
            _ => None,
        }
    }
}

/// Renders a themed rounded progress bar on `WM_DRAWITEM`.
pub unsafe fn draw_progress_bar(
    dis: &DrawItemStruct,
    pct: u32,
    label: &str,
    font: Hfont,
    theme: &ThemePalette,
) {
    let clamped = pct.min(100);
    let bg_b = CreateSolidBrush(theme.bg);
    FillRect(dis.h_dc, &dis.rc_item, bg_b);
    DeleteObject(bg_b);

    let track_b = CreateSolidBrush(theme.surface);
    let track_p = CreatePen(PS_SOLID, 1, theme.border);
    let ob = SelectObject(dis.h_dc, track_b);
    let op = SelectObject(dis.h_dc, track_p);
    RoundRect(
        dis.h_dc,
        dis.rc_item.left,
        dis.rc_item.top,
        dis.rc_item.right,
        dis.rc_item.bottom,
        8,
        8,
    );
    SelectObject(dis.h_dc, op);
    SelectObject(dis.h_dc, ob);
    DeleteObject(track_p);
    DeleteObject(track_b);

    let w = dis.rc_item.right - dis.rc_item.left;
    if clamped > 0 && w > 4 {
        let fill_w = ((w - 2) * clamped as i32) / 100;
        if fill_w > 2 {
            let fill_col = if clamped >= 100 { COL_TIER_A } else { theme.primary };
            let fb = CreateSolidBrush(fill_col);
            let fp = CreatePen(PS_SOLID, 1, fill_col);
            let ob2 = SelectObject(dis.h_dc, fb);
            let op2 = SelectObject(dis.h_dc, fp);
            RoundRect(
                dis.h_dc,
                dis.rc_item.left + 1,
                dis.rc_item.top + 1,
                (dis.rc_item.left + 1 + fill_w).min(dis.rc_item.right - 1),
                dis.rc_item.bottom - 1,
                6,
                6,
            );
            SelectObject(dis.h_dc, op2);
            SelectObject(dis.h_dc, ob2);
            DeleteObject(fp);
            DeleteObject(fb);
        }
    }

    SetBkMode(dis.h_dc, TRANSPARENT);
    let old_f = SelectObject(dis.h_dc, font);
    SetTextColor(dis.h_dc, theme.text);
    let mut rc = dis.rc_item;
    let wtxt = wide(label);
    DrawTextW(
        dis.h_dc,
        wtxt.as_ptr(),
        -1,
        &mut rc,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
    );
    SelectObject(dis.h_dc, old_f);
}

#[repr(C)]
pub struct IconInfo {
    pub f_icon: i32,
    pub x_hotspot: u32,
    pub y_hotspot: u32,
    pub hbm_mask: *mut c_void,
    pub hbm_color: *mut c_void,
}

/// RAII guard for Win32 GDI handles (`HFONT`, `HBRUSH`, `HPEN`, `HBITMAP`).
pub struct GdiGuard(pub *mut c_void);

impl Drop for GdiGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                DeleteObject(self.0);
            }
        }
    }
}

/// Builds a crisp 32x32 branded APVM icon in memory (rounded blue tile + emerald Android-style core).
pub fn create_apvm_icon() -> Hicon {
    const W: usize = 32;
    const H: usize = 32;
    let mut pixels = vec![0u32; W * H];
    for y in 0..H {
        for x in 0..W {
            let dx = (x as f32 - 15.5).abs();
            let dy = (y as f32 - 15.5).abs();
            // Rounded square badge
            let in_badge = dx <= 14.0 && dy <= 14.0 && (dx <= 10.0 || dy <= 10.0 || (dx - 10.0).hypot(dy - 10.0) <= 4.0);
            if !in_badge {
                continue;
            }
            // Inner emerald "A" / visor accent
            let in_visor = (11..=15).contains(&y) && (8..=23).contains(&x);
            let in_body = (16..=24).contains(&y) && (9..=22).contains(&x);
            let px = if in_visor {
                0xFF10_B981u32 // emerald
            } else if in_body {
                0xFF3B_82F6u32 // bright blue
            } else {
                0xFF1E_293Bu32 // dark slate
            };
            pixels[y * W + x] = px;
        }
    }
    unsafe {
        let color_bmp = CreateBitmap(W as i32, H as i32, 1, 32, pixels.as_ptr() as *const c_void);
        let mask_bytes = [0u8; W * H / 8];
        let mask_bmp = CreateBitmap(W as i32, H as i32, 1, 1, mask_bytes.as_ptr() as *const c_void);
        let ii = IconInfo {
            f_icon: 1,
            x_hotspot: 0,
            y_hotspot: 0,
            hbm_mask: mask_bmp,
            hbm_color: color_bmp,
        };
        let ico = CreateIconIndirect(&ii);
        if !color_bmp.is_null() {
            DeleteObject(color_bmp);
        }
        if !mask_bmp.is_null() {
            DeleteObject(mask_bmp);
        }
        ico
    }
}

/// Shows a clean native dialog box (used when GUI has no console attached).
pub fn show_message_box(title: &str, body: &str, warning: bool) {
    unsafe {
        let wt = wide(title);
        let wb = wide(body);
        MessageBoxW(
            ptr::null_mut(),
            wb.as_ptr(),
            wt.as_ptr(),
            MB_OK | if warning { MB_ICONWARNING } else { MB_ICONINFORMATION },
        );
    }
}
