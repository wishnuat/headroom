//! Executor against a fake tree: real deletes and real NTFS compression, only inside a temp folder.

use headroom_lib::exec::{run, size_on_disk, RemoveMode, RunEvent};
use headroom_lib::guard::Guard;
use headroom_lib::model::{Action, Category, Env, Finding, Item, Risk, MB};
use std::fs::{self, File, FileTimes};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

struct Fx {
    root: PathBuf,
    env: Env,
}
impl Drop for Fx {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn fx(name: &str) -> Fx {
    let root = std::env::temp_dir().join(format!("headroom-exec-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    Fx { env: Env::fake(&root), root }
}

fn write(path: &Path, bytes: &[u8], age: Duration) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
    let t = SystemTime::now() - age;
    File::options().write(true).open(path).unwrap().set_times(FileTimes::new().set_modified(t)).unwrap();
}

fn finding(id: &str, risk: Risk, action: Action, paths: &[&Path]) -> Finding {
    Finding {
        id: id.into(),
        category: Category::Caches,
        title: id.into(),
        detail: String::new(),
        risk,
        bytes: 1,
        estimated: false,
        items: paths.iter().map(|p| Item { path: p.to_string_lossy().into_owned(), bytes: fs::metadata(p).map(|m| m.len()).unwrap_or(0), modified: None, note: None }).collect(),
        action,
        auto: true,
    }
}

fn go(f: &Fx, sel: &[Finding], mode: RemoveMode) -> (Vec<headroom_lib::exec::StepResult>, String) {
    let guard = Guard::new(&f.env, &[]);
    let log = Mutex::new(String::new());
    let r = run(&f.env, &guard, sel, mode, &f.root.join("logs"), &f.root.join("admin"), &|e| {
        if let RunEvent::Done { log: l, .. } = e {
            *log.lock().unwrap() = l;
        }
    });
    let l = log.into_inner().unwrap();
    (r, l)
}

#[test]
fn delete_contents_keeps_recent_files_and_the_folder() {
    let f = fx("temp");
    let old = f.env.temp.join(r"sub\old.tmp");
    let fresh = f.env.temp.join("fresh.tmp");
    write(&old, &[1u8; 4096], Duration::from_secs(3 * 86_400));
    write(&fresh, &[1u8; 4096], Duration::ZERO);
    let (r, log) = go(&f, &[finding("temp", Risk::Safe, Action::DeleteContents { min_age_hours: 24 }, &[&f.env.temp])], RemoveMode::Permanent);
    assert!(!old.exists(), "old file deleted");
    assert!(!f.env.temp.join("sub").exists(), "emptied subfolder removed");
    assert!(fresh.exists(), "file in use (fresh) kept");
    assert!(f.env.temp.is_dir(), "the Temp folder itself stays");
    assert_eq!(r[0].freed, 4096);
    let csv = fs::read_to_string(&log).unwrap();
    assert!(csv.contains("old.tmp") && csv.contains("deleted"));
}

#[test]
fn guard_blocks_forged_findings_at_execution_time() {
    let f = fx("forged");
    // paths a buggy detector (or a tampered request) might send
    let system_file = f.env.windir.join(r"System32\important.dll");
    let other_user = f.root.join(r"Users\other\Documents\thesis.docx");
    let top_level = f.env.documents.clone();
    write(&system_file, b"x", Duration::ZERO);
    write(&other_user, b"x", Duration::ZERO);
    write(&top_level.join("keep.txt"), b"x", Duration::ZERO);
    let sel = vec![
        finding("bad1", Risk::Review, Action::RemoveUserFiles, &[&system_file, &other_user, &top_level]),
        finding("bad2", Risk::Safe, Action::DeleteContents { min_age_hours: 0 }, &[&f.env.windir]),
    ];
    let (r, log) = go(&f, &sel, RemoveMode::Permanent);
    assert!(system_file.exists() && other_user.exists() && top_level.join("keep.txt").exists(), "nothing protected was touched");
    assert_eq!(r.iter().map(|x| x.freed).sum::<u64>(), 0);
    assert!(fs::read_to_string(&log).unwrap().contains("refused"));
}

#[test]
fn permanent_removal_of_user_files() {
    let f = fx("remove");
    let a = f.env.downloads.join("old_report.csv");
    let d = f.env.profile.join(r".android\avd\Pixel.avd");
    write(&a, &[0u8; 1000], Duration::ZERO);
    write(&d.join("userdata.img"), &[0u8; 2000], Duration::ZERO);
    let (r, _) = go(&f, &[finding("dl", Risk::Review, Action::RemoveUserFiles, &[&a, &d])], RemoveMode::Permanent);
    assert!(!a.exists() && !d.exists());
    assert_eq!(r[0].done, 2);
}

#[test]
fn compression_shrinks_text_and_keeps_content() {
    let f = fx("compress");
    let dir = f.env.documents.join(r"Reports\Daily");
    let file = dir.join("data.csv");
    let row = "2026-11-26,356938035643809,DT-102,PIT NORTH,ACTIVE,123.4\n";
    let text = row.repeat((4 * MB as usize) / row.len());
    write(&file, text.as_bytes(), Duration::ZERO);
    let before = size_on_disk(&file);
    let (r, _) = go(&f, &[finding("compress", Risk::Safe, Action::Compress, &[&dir])], RemoveMode::Permanent);
    let after = size_on_disk(&file);
    assert!(after < before / 2, "on-disk size {before} → {after}");
    assert_eq!(fs::read_to_string(&file).unwrap(), text, "content unchanged");
    assert!(r[0].freed > 0);
}
