// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // Started by Chrome for the extension: relay messages, no window.
    if study_assistant_lib::native::started_by_browser() {
        std::process::exit(study_assistant_lib::native::run_host());
    }
    study_assistant_lib::run()
}
