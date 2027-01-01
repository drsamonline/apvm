pub mod layout;
pub mod library;
pub mod settings_dlg;
pub mod webview;
pub mod win32;
pub mod winapi;

pub use layout::{compute_layout, count_nodes, inflate_layout, Rect, SizeSpec, ViewKind, ViewNode};
pub use library::{run_library_gui, LibraryCallbacks, LibraryEntry, UiProgressSender};
pub use settings_dlg::UiPrefs;
pub use webview::{extract_web_assets, launch_webview_app};
pub use win32::run_native_window;

/// Displays a Yes/No/Cancel dialog (`Some(true)`=Yes, `Some(false)`=No, `None`=Cancel).
pub fn show_yes_no_cancel_dialog(title: &str, body: &str) -> Option<bool> {
    #[cfg(windows)]
    {
        winapi::show_yes_no_cancel(title, body)
    }
    #[cfg(not(windows))]
    {
        let _ = (title, body);
        Some(false)
    }
}

/// Displays a native informational or warning message box (used when no console is attached).
pub fn show_alert(title: &str, body: &str, warning: bool) {
    #[cfg(windows)]
    {
        winapi::show_message_box(title, body, warning);
    }
    #[cfg(not(windows))]
    {
        let _ = (title, body, warning);
    }
}

/// Displays a native Yes/No confirmation dialog.
pub fn show_confirm_dialog(title: &str, body: &str) -> bool {
    #[cfg(windows)]
    {
        winapi::show_confirm(title, body)
    }
    #[cfg(not(windows))]
    {
        let _ = (title, body);
        true
    }
}
