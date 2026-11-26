pub mod admin;
pub mod detect;
pub mod exec;
pub mod guard;
pub mod model;
pub mod planner;
pub mod util;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}