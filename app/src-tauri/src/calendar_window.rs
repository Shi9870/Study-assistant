//! The calendar window: imported calendars, the user's own events and the
//! keyword rules, around a week view (calendar.html).

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

const LABEL: &str = "calendar";

/// Opens the window, or brings it to the front if it is already open.
/// Async: creating a window from a sync command can deadlock on Windows.
#[tauri::command]
pub async fn open_calendar_window(app: AppHandle) -> Result<(), String> {
    if let Some(w) = app.get_webview_window(LABEL) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return Ok(());
    }
    WebviewWindowBuilder::new(&app, LABEL, WebviewUrl::App("calendar.html".into()))
        .title("行事曆")
        .inner_size(1040.0, 700.0)
        .min_inner_size(820.0, 560.0)
        .center()
        .build()
        .map(|_| ())
        .map_err(|e| e.to_string())
}
