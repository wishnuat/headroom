//! Executor. Every path passes through the Guard immediately before it is touched.

use crate::guard::Guard;
use crate::model::*;
use crate::util::{disk_space, now_ms, unix_ms, WideNull};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum RemoveMode {
    RecycleBin,
    Permanent,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct StepResult {
    pub id: String,
    pub title: String,
    /// Space actually given back to the drive (measured where possible).
    pub freed: u64,
    /// Moved to the Recycle Bin: still uses space until it's emptied.
    pub recycled: u64,
    pub done: usize,
    pub skipped: usize,
    pub errors: Vec<String>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum RunEvent {
    Step { id: String, title: String },
    StepDone { result: StepResult },
    AdminPrompt,
    Done { before_free: u64, after_free: u64, log: String, results: Vec<StepResult> },
}

/// CSV log of every path touched.
pub struct Log {
    file: Option<std::fs::File>,
    pub path: PathBuf,
}

impl Log {
    pub fn create(dir: &Path) -> Self {
        let _ = std::fs::create_dir_all(dir);
        let path = dir.join(format!("headroom-{}.csv", now_ms()));
        let mut file = std::fs::File::create(&path).ok();
        if let Some(f) = file.as_mut() {
            let _ = f.write_all("\u{feff}time,finding,action,path,bytes,result\r\n".as_bytes());
        }
        Self { file, path }
    }
    pub fn row(&mut self, finding: &str, action: &str, path: &str, bytes: u64, result: &str) {
        if let Some(f) = self.file.as_mut() {
            let q = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
            let _ = write!(f, "{},{},{},{},{},{}\r\n", now_ms(), q(finding), action, q(path), bytes, q(result));
        }
    }
}

fn file_len(p: &Path) -> u64 {
    std::fs::symlink_metadata(p).map(|m| m.len()).unwrap_or(0)
}

/// Bytes a file actually occupies (smaller than its length once NTFS-compressed).
pub fn size_on_disk(path: &Path) -> u64 {
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::GetCompressedFileSizeW;
    let w = path.as_os_str().encode_wide_null();
    let mut high = 0u32;
    let low = unsafe { GetCompressedFileSizeW(PCWSTR(w.as_ptr()), Some(&mut high)) };
    if low == u32::MAX && high == 0 {
        return file_len(path);
    }
    ((high as u64) << 32) | low as u64
}

fn dir_on_disk(dir: &Path) -> u64 {
    WalkDir::new(dir).follow_links(false).into_iter().filter_map(Result::ok).filter(|e| e.file_type().is_file()).map(|e| size_on_disk(e.path())).sum()
}

// ---------------------------------------------------------------- actions

fn delete_contents(f: &Finding, min_age_h: u32, guard: &Guard, log: &mut Log, r: &mut StepResult) {
    let cutoff = now_ms().saturating_sub(min_age_h as u64 * 3_600_000);
    for it in &f.items {
        let root = Path::new(&it.path);
        let entries: Vec<PathBuf> = if root.is_dir() {
            WalkDir::new(root).min_depth(1).contents_first(true).follow_links(false).into_iter().filter_map(Result::ok).map(|e| e.into_path()).collect()
        } else {
            vec![root.to_path_buf()]
        };
        for p in entries {
            if let Err(e) = guard.check(&p) {
                r.skipped += 1;
                log.row(&f.id, "refused", &p.to_string_lossy(), 0, &e);
                continue;
            }
            let Ok(m) = std::fs::symlink_metadata(&p) else { continue };
            if m.is_dir() {
                let _ = std::fs::remove_dir(&p); // only succeeds when empty
                continue;
            }
            if m.modified().map(unix_ms).unwrap_or(0) > cutoff {
                r.skipped += 1;
                continue;
            }
            match std::fs::remove_file(&p) {
                Ok(()) => {
                    r.freed += m.len();
                    r.done += 1;
                    log.row(&f.id, "deleted", &p.to_string_lossy(), m.len(), "ok");
                }
                Err(e) => {
                    r.skipped += 1; // usually "in use"
                    log.row(&f.id, "skipped", &p.to_string_lossy(), m.len(), &e.to_string());
                }
            }
        }
    }
}

/// Send paths to the Recycle Bin via the shell (restorable from Explorer).
pub fn recycle(paths: &[PathBuf]) -> Result<(), String> {
    use windows::Win32::UI::Shell::{SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FO_DELETE, SHFILEOPSTRUCTW};
    if paths.is_empty() {
        return Ok(());
    }
    let mut from: Vec<u16> = Vec::new();
    for p in paths {
        from.extend(p.as_os_str().encode_wide_null()); // each path ends with \0 …
    }
    from.push(0); // … and the list ends with an extra \0
    let mut op = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: windows::core::PCWSTR(from.as_ptr()),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI).0 as u16,
        ..Default::default()
    };
    let rc = unsafe { SHFileOperationW(&mut op) };
    if rc != 0 {
        return Err(format!("Recycle Bin operation failed (code {rc})"));
    }
    if op.fAnyOperationsAborted.as_bool() {
        return Err("Recycle Bin operation was aborted".into());
    }
    Ok(())
}

fn remove_user_files(f: &Finding, mode: RemoveMode, guard: &Guard, log: &mut Log, r: &mut StepResult) {
    let mut ok_paths = Vec::new();
    for it in &f.items {
        let p = PathBuf::from(&it.path);
        if let Err(e) = guard.check(&p) {
            r.skipped += 1;
            log.row(&f.id, "refused", &it.path, it.bytes, &e);
            continue;
        }
        if !p.exists() {
            continue;
        }
        ok_paths.push((p, it.bytes));
    }
    match mode {
        RemoveMode::Permanent => {
            for (p, bytes) in ok_paths {
                let res = if p.is_dir() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
                match res {
                    Ok(()) => {
                        r.freed += bytes;
                        r.done += 1;
                        log.row(&f.id, "deleted", &p.to_string_lossy(), bytes, "ok");
                    }
                    Err(e) => {
                        r.skipped += 1;
                        log.row(&f.id, "skipped", &p.to_string_lossy(), bytes, &e.to_string());
                    }
                }
            }
        }
        RemoveMode::RecycleBin => {
            // in batches, so one locked file doesn't block everything
            for chunk in ok_paths.chunks(200) {
                let paths: Vec<PathBuf> = chunk.iter().map(|(p, _)| p.clone()).collect();
                let res = recycle(&paths);
                for (p, bytes) in chunk {
                    if !p.exists() {
                        r.recycled += bytes;
                        r.done += 1;
                        log.row(&f.id, "recycled", &p.to_string_lossy(), *bytes, "ok");
                    } else {
                        r.skipped += 1;
                        log.row(&f.id, "skipped", &p.to_string_lossy(), *bytes, res.as_ref().err().map(|s| s.as_str()).unwrap_or("still present"));
                    }
                }
            }
        }
    }
}

fn compress(f: &Finding, guard: &Guard, log: &mut Log, r: &mut StepResult) {
    use std::os::windows::process::CommandExt;
    for it in &f.items {
        let dir = Path::new(&it.path);
        if let Err(e) = guard.check(dir) {
            r.skipped += 1;
            log.row(&f.id, "refused", &it.path, 0, &e);
            continue;
        }
        let before = dir_on_disk(dir);
        let status = std::process::Command::new("compact.exe")
            .arg("/c")
            .arg(format!("/s:{}", dir.display()))
            .args(["/i", "/q"])
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        let after = dir_on_disk(dir);
        let saved = before.saturating_sub(after);
        match status {
            Ok(s) if s.success() || saved > 0 => {
                r.freed += saved;
                r.done += 1;
                log.row(&f.id, "compressed", &it.path, saved, "ok");
            }
            Ok(s) => {
                r.errors.push(format!("{}: compact exited with {s}", it.path));
                log.row(&f.id, "compress-failed", &it.path, 0, &s.to_string());
            }
            Err(e) => {
                r.errors.push(e.to_string());
                log.row(&f.id, "compress-failed", &it.path, 0, &e.to_string());
            }
        }
    }
}

fn empty_recycle_bin(f: &Finding, drive: &Path, log: &mut Log, r: &mut StepResult) {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::{SHEmptyRecycleBinW, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND};
    let before = crate::detect::recycle_bin_bytes(drive).unwrap_or(0);
    let w = drive.as_os_str().encode_wide_null();
    let res = unsafe { SHEmptyRecycleBinW(None, PCWSTR(w.as_ptr()), SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND) };
    let after = crate::detect::recycle_bin_bytes(drive).unwrap_or(0);
    r.freed += before.saturating_sub(after);
    match res {
        Ok(()) => {
            r.done += 1;
            log.row(&f.id, "emptied", "Recycle Bin", r.freed, "ok");
        }
        Err(e) => r.errors.push(e.message()),
    }
}

/// Run the selected findings. Non-admin steps run first; admin tasks run together behind one UAC prompt.
pub fn run(env: &Env, guard: &Guard, selected: &[Finding], mode: RemoveMode, log_dir: &Path, admin_script_dir: &Path, emit: &dyn Fn(RunEvent)) -> Vec<StepResult> {
    let before_free = disk_space(&env.system_drive).map(|d| d.0).unwrap_or(0);
    let mut log = Log::create(log_dir);
    let mut results = Vec::new();
    let mut admin_tasks: Vec<(&Finding, AdminTask)> = Vec::new();

    for f in selected {
        let mut r = StepResult { id: f.id.clone(), title: f.title.clone(), ..Default::default() };
        match &f.action {
            Action::Admin { task } => {
                admin_tasks.push((f, task.clone()));
                continue;
            }
            Action::None => continue,
            _ => {}
        }
        emit(RunEvent::Step { id: f.id.clone(), title: f.title.clone() });
        match &f.action {
            Action::DeleteContents { min_age_hours } => delete_contents(f, *min_age_hours, guard, &mut log, &mut r),
            Action::RemoveUserFiles => remove_user_files(f, mode, guard, &mut log, &mut r),
            Action::Compress => compress(f, guard, &mut log, &mut r),
            Action::EmptyRecycleBin => empty_recycle_bin(f, &env.system_drive, &mut log, &mut r),
            _ => {}
        }
        emit(RunEvent::StepDone { result: r.clone() });
        results.push(r);
    }

    if !admin_tasks.is_empty() {
        // search-index rebuild also keeps Downloads out of content indexing (no admin needed for that part)
        if admin_tasks.iter().any(|(_, t)| *t == AdminTask::RebuildSearchIndex) {
            crate::admin::exclude_from_content_index(&env.downloads);
        }
        emit(RunEvent::AdminPrompt);
        for (f, _) in &admin_tasks {
            emit(RunEvent::Step { id: f.id.clone(), title: f.title.clone() });
        }
        let tasks: Vec<AdminTask> = admin_tasks.iter().map(|(_, t)| t.clone()).collect();
        let outcome = crate::admin::run_elevated(env, &tasks, admin_script_dir);
        for (f, task) in &admin_tasks {
            let mut r = StepResult { id: f.id.clone(), title: f.title.clone(), ..Default::default() };
            match &outcome {
                Ok(res) => match res.iter().find(|x| &x.task == task) {
                    Some(x) if x.ok => {
                        r.freed = x.freed;
                        r.done = 1;
                        log.row(&f.id, "admin", &format!("{task:?}"), x.freed, "ok");
                    }
                    Some(x) => {
                        r.errors.push(x.error.clone().unwrap_or_else(|| "failed".into()));
                        log.row(&f.id, "admin", &format!("{task:?}"), 0, x.error.as_deref().unwrap_or("failed"));
                    }
                    None => r.errors.push("no result from the administrator step".into()),
                },
                Err(e) => {
                    r.errors.push(e.clone());
                    log.row(&f.id, "admin", &format!("{task:?}"), 0, e);
                }
            }
            emit(RunEvent::StepDone { result: r.clone() });
            results.push(r);
        }
    }

    let after_free = disk_space(&env.system_drive).map(|d| d.0).unwrap_or(0);
    emit(RunEvent::Done { before_free, after_free, log: log.path.to_string_lossy().into_owned(), results: results.clone() });
    results
}
