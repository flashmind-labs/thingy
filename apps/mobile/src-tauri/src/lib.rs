#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    thingy_desktop_lib::run_with(tauri::generate_context!());
}
