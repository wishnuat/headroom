pub mod admin;
pub mod detect;
pub mod exec;
pub mod guard;
pub mod model;
pub mod planner;
pub mod util;

use detect::ScanOpts;
use exec::{RemoveMode, RunEvent};
use model::{Env, Finding, Risk};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{ipc::Channel, AppHandle, Manager, State};

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub downloads_days: u64,
    pub never_touch: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self { downloads_days: 90, never_touch: Vec::new() }
    }
}

#[derive(Default)]
struct AppState {
    findings: Mutex<Vec<Finding>>,
    busy: Mutex<bool>,
}

fn data_dir(app: &AppHandle) -> PathBuf {
    app.path().app_data_dir().unwrap_or_else(|_| std::env::temp_dir().join("Headroom"))
}

fn load_settings(app: &AppHandle) -> Settings {
    std::fs::read(data_dir(app).join("settings.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Disk {
    drive: String,
    free: u64,
    total: u64,
}

#[tauri::command]
fn get_disk() -> Disk {
    let env = Env::current();
    let (free, total) = util::disk_space(&env.system_drive).unwrap_or((0, 0));
    Disk { drive: env.system_drive.to_string_lossy().trim_end_matches('\\').to_string(), free, total }
}

#[tauri::command]
fn get_settings(app: AppHandle) -> Settings {
    load_settings(&app)
}

#[tauri::command]
fn save_settings(app: AppHandle, settings: Settings) -> Result<(), String> {
    let dir = data_dir(&app);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("settings.json"), serde_json::to_vec_pretty(&settings).unwrap()).map_err(|e| e.to_string())
}

#[derive(Serialize, Clone)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum ScanEvent {
    Progress { label: String },
    Done { findings: Vec<Finding>, millis: u64 },
}

#[tauri::command]
async fn scan(app: AppHandle, on_event: Channel<ScanEvent>, state: State<'_, AppState>) -> Result<(), String> {
    let s = load_settings(&app);
    let opts = ScanOpts { downloads_days: s.downloads_days.max(7), never_touch: s.never_touch };
    let ch = on_event.clone();
    let t0 = std::time::Instant::now();
    let findings = tauri::async_runtime::spawn_blocking(move || {
        detect::run_all(&Env::current(), &opts, &|label| {
            let _ = ch.send(ScanEvent::Progress { label: label.to_string() });
        })
    })
    .await
    .map_err(|e| e.to_string())?;
    *state.findings.lock().unwrap() = findings.clone();
    let _ = on_event.send(ScanEvent::Done { findings, millis: t0.elapsed().as_millis() as u64 });
    Ok(())
}

/// Ids the planner suggests to free `need` bytes (None = only the safe ones).
#[tauri::command]
fn plan(need: Option<u64>, state: State<'_, AppState>) -> Vec<String> {
    planner::plan(&state.findings.lock().unwrap(), need)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Selection {
    id: String,
    /// Item paths the user unticked.
    #[serde(default)]
    excluded: Vec<String>,
}

/// Run a selection. Only ids from the last scan are accepted and the paths come from that scan,
/// never from the UI, so a tampered request can't name arbitrary files.
#[tauri::command]
async fn run(app: AppHandle, selection: Vec<Selection>, mode: RemoveMode, on_event: Channel<RunEvent>, state: State<'_, AppState>) -> Result<(), String> {
    {
        let mut busy = state.busy.lock().unwrap();
        if *busy {
            return Err("A cleanup is already running.".into());
        }
        *busy = true;
    }
    let chosen: Vec<Finding> = {
        let all = state.findings.lock().unwrap();
        selection
            .iter()
            .filter_map(|s| {
                let mut f = all.iter().find(|f| f.id == s.id && f.actionable())?.clone();
                let ex: HashSet<&String> = s.excluded.iter().collect();
                f.items.retain(|i| !ex.contains(&i.path));
                let measured = f.risk != Risk::Admin && !f.items.is_empty();
                if measured {
                    f.bytes = f.items.iter().map(|i| i.bytes).sum();
                }
                (f.bytes > 0 || matches!(f.action, model::Action::EmptyRecycleBin | model::Action::Admin { .. })).then_some(f)
            })
            .collect()
    };
    let dir = data_dir(&app);
    let settings = load_settings(&app);
    let res = tauri::async_runtime::spawn_blocking(move || {
        let env = Env::current();
        let guard = guard::Guard::new(&env, &settings.never_touch);
        exec::run(&env, &guard, &chosen, mode, &dir.join("logs"), &dir.join("admin"), &|e| {
            let _ = on_event.send(e);
        });
    })
    .await;
    *state.busy.lock().unwrap() = false;
    // findings are stale after a run
    state.findings.lock().unwrap().clear();
    res.map_err(|e| e.to_string())
}

#[tauri::command]
fn open_path(path: String) -> Result<(), String> {
    tauri_plugin_opener::open_path(path, None::<&str>).map_err(|e| e.to_string())
}

#[tauri::command]
fn reveal_path(path: String) -> Result<(), String> {
    tauri_plugin_opener::reveal_item_in_dir(path).map_err(|e| e.to_string())
}

#[tauri::command]
fn open_recycle_bin() {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("explorer.exe").arg("shell:RecycleBinFolder").creation_flags(0x0800_0000).spawn();
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run_app() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![get_disk, get_settings, save_settings, scan, plan, run, open_path, reveal_path, open_recycle_bin])
        .run(tauri::generate_context!())
        .expect("error while running Headroom");
}
