pub mod timer;

/// Phase 0 smoke test: confirms the WebView <-> Rust IPC path works.
#[tauri::command]
fn ping() -> String {
    format!(
        "pong from Rust (study-assistant v{})",
        env!("CARGO_PKG_VERSION")
    )
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![ping])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
