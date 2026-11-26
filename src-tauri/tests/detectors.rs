//! Detectors against a generated fake profile. Nothing outside a temp folder is read or written.

use headroom_lib::detect::{self, ScanOpts};
use headroom_lib::model::{Action, Env, Finding, Risk, GB, MB};
use std::fs::{self, File, FileTimes};
use std::os::windows::fs::FileTimesExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const DAY: Duration = Duration::from_secs(86_400);

struct Fixture {
    root: PathBuf,
    env: Env,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn file(path: &Path, len: u64, created_ago: Duration, modified_ago: Duration) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut f = File::create(path).unwrap();
    // unique content per file (otherwise every zero-filled file of the same size is a true duplicate)
    std::io::Write::write_all(&mut f, path.to_string_lossy().as_bytes()).unwrap();
    f.set_len(len).unwrap();
    let now = SystemTime::now();
    f.set_times(FileTimes::new().set_created(now - created_ago).set_modified(now - modified_ago)).unwrap();
}

fn set_dir_created(dir: &Path, ago: Duration) {
    use std::os::windows::fs::OpenOptionsExt;
    // FILE_FLAG_BACKUP_SEMANTICS is needed to open a directory handle
    let f = fs::OpenOptions::new().write(true).custom_flags(0x0200_0000).open(dir).unwrap();
    f.set_times(FileTimes::new().set_created(SystemTime::now() - ago)).unwrap();
}

fn content(path: &Path, bytes: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

fn fixture(name: &str) -> Fixture {
    let root = std::env::temp_dir().join(format!("headroom-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let env = Env::fake(&root);
    let z = Duration::ZERO;

    // caches
    file(&env.temp.join("old.tmp"), MB, 3 * DAY, 3 * DAY);
    file(&env.temp.join("in-use.tmp"), MB, z, z);
    file(&env.local.join(r"Google\Chrome\User Data\Default\Cache\Cache_Data\f_000001"), 2 * MB, DAY, DAY);
    file(&env.profile.join(r".gradle\caches\modules-2\x.jar"), 3 * MB, DAY, DAY);

    // downloads
    let dl = &env.downloads;
    file(&dl.join("report_old.csv"), MB, 200 * DAY, 200 * DAY);
    file(&dl.join("budget_edited.xlsx"), MB, 200 * DAY, 150 * DAY);
    file(&dl.join("fresh.pdf"), MB, z, z);
    file(&dl.join("setup_tool.exe"), 2 * MB, 60 * DAY, 60 * DAY);
    content(&dl.join("photo.jpg"), &vec![7u8; 200 * 1024]);
    content(&dl.join("photo (1).jpg"), &vec![7u8; 200 * 1024]);
    content(&dl.join("other.jpg"), &vec![9u8; 200 * 1024]); // same size, different content
    file(&dl.join("dataset.zip"), MB, DAY, DAY);
    file(&dl.join(r"dataset\part1.csv"), MB, DAY, DAY);
    // extracted yesterday from an archive that preserved 2019 timestamps: NOT an old download
    file(&dl.join(r"Game_Repack\data\fg-01.bin"), 2 * MB, 2500 * DAY, 2500 * DAY);
    // an edited file inside a folder: must stay protected whatever the folder's dates are
    file(&dl.join(r"Reports 2025\plan_edited.xlsx"), MB, 300 * DAY, 200 * DAY);
    set_dir_created(&dl.join("Reports 2025"), 300 * DAY);

    // documents: a big CSV folder, plus one under a never-touch rule
    file(&env.documents.join(r"Reports\Daily\2026.csv"), 120 * MB, DAY, DAY);
    file(&env.documents.join(r"PRIVATE\ids\list.csv"), 120 * MB, DAY, DAY);
    file(&env.documents.join(r"Photos\Trip\big.jpg"), 300 * MB, DAY, DAY); // not compressible type

    // developer
    file(&env.profile.join(r".android\avd\Pixel_8.avd\userdata.img"), 5 * MB, DAY, DAY);
    file(&env.local.join(r"Docker\wsl\disk\docker_data.vhdx"), 2 * GB, DAY, DAY);
    file(&env.local.join(r"Packages\CanonicalUbuntu\LocalState\ext4.vhdx"), 10 * MB, DAY, DAY);

    // system
    file(&env.windir.join(r"SoftwareDistribution\Download\kb123.cab"), 150 * MB, DAY, DAY);

    Fixture { root, env }
}

fn find<'a>(fs: &'a [Finding], id: &str) -> &'a Finding {
    fs.iter().find(|f| f.id == id).unwrap_or_else(|| panic!("no finding {id}: {:?}", fs.iter().map(|f| &f.id).collect::<Vec<_>>()))
}

fn names(f: &Finding) -> Vec<String> {
    let mut v: Vec<String> = f.items.iter().map(|i| Path::new(&i.path).file_name().unwrap().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

#[test]
fn caches_skip_files_in_use() {
    let fx = fixture("caches");
    let fs = detect::caches(&fx.env);
    assert_eq!(find(&fs, "temp").bytes, MB, "only the 3-day-old temp file counts");
    assert_eq!(find(&fs, "browser-cache").bytes, 2 * MB);
    assert_eq!(find(&fs, "dev-cache").bytes, 3 * MB);
    assert!(fs.iter().all(|f| f.risk == Risk::Safe));
    assert!(matches!(find(&fs, "temp").action, Action::DeleteContents { min_age_hours: 24 }));
}

#[test]
fn downloads_are_triaged_without_double_counting() {
    let fx = fixture("downloads");
    let fs = detect::downloads(&fx.env, &ScanOpts::default());
    assert_eq!(names(find(&fs, "dl-duplicates")), ["photo (1).jpg"], "keeps the shorter name, ignores same-size different content");
    assert_eq!(names(find(&fs, "dl-extracted")), ["dataset.zip"]);
    assert_eq!(names(find(&fs, "dl-installers")), ["setup_tool.exe"]);
    assert_eq!(names(find(&fs, "dl-old")), ["report_old.csv"], "old + never edited only");
    let edited = find(&fs, "dl-edited");
    assert_eq!(names(edited), ["budget_edited.xlsx", "plan_edited.xlsx"]);
    assert_eq!(edited.risk, Risk::Info, "edited files are protected, never actionable");
    assert!(!edited.actionable());
    // nothing appears twice, and fresh files are never listed
    let all: Vec<String> = fs.iter().flat_map(|f| f.items.iter().map(|i| i.path.clone())).collect();
    let unique: std::collections::HashSet<_> = all.iter().collect();
    assert_eq!(all.len(), unique.len());
    assert!(!all.iter().any(|p| p.ends_with("fresh.pdf")));
    assert!(!all.iter().any(|p| p.ends_with("fg-01.bin")), "freshly extracted files keep old timestamps but are not old downloads");
}

#[test]
fn compression_targets_big_text_folders_and_respects_never_touch() {
    let fx = fixture("compress");
    let opts = ScanOpts { never_touch: vec![fx.env.documents.join("PRIVATE").to_string_lossy().into_owned()], ..Default::default() };
    let all = detect::run_all(&fx.env, &opts, &|_| {});
    let c = find(&all, "compress");
    assert_eq!(names(c), ["Daily"], "PRIVATE is excluded by the rule; photos aren't compressible");
    assert!(c.estimated);
    assert_eq!(c.bytes, (120 * MB) as f64 as u64 * 70 / 100);
}

#[test]
fn developer_and_system_findings() {
    let fx = fixture("dev");
    let dev = detect::developer(&fx.env);
    assert_eq!(find(&dev, "docker-vhdx").risk, Risk::Admin);
    assert_eq!(names(find(&dev, "android-avd")), ["Pixel_8.avd"]);
    assert!(!find(&dev, "android-avd").auto, "emulators are never removed automatically");
    let wsl = find(&dev, "wsl");
    assert_eq!(wsl.risk, Risk::Info, "WSL distros are report-only");
    let sys = detect::system(&fx.env);
    assert_eq!(find(&sys, "win-update").bytes, 150 * MB);
}

#[test]
fn run_all_never_lists_protected_paths() {
    let fx = fixture("all");
    let all = detect::run_all(&fx.env, &ScanOpts::default(), &|_| {});
    let g = headroom_lib::guard::Guard::new(&fx.env, &[]);
    for f in all.iter().filter(|f| matches!(f.action, Action::RemoveUserFiles | Action::Compress)) {
        for i in &f.items {
            assert!(g.check(Path::new(&i.path)).is_ok(), "{} lists a protected path {}", f.id, i.path);
        }
    }
    assert!(all.windows(2).all(|w| w[0].bytes >= w[1].bytes), "sorted by size");
}
