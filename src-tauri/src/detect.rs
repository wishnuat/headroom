//! Detectors: each looks at known places under `Env` and returns findings with measured (or clearly
//! estimated) sizes. Nothing here modifies the filesystem.

use crate::model::*;
use crate::util::{now_ms, size_of, size_of_contents_older_than, unix_ms};
use rayon::prelude::*;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

#[derive(Clone, Debug)]
pub struct ScanOpts {
    /// Downloads older than this many days are considered (default 90).
    pub downloads_days: u64,
    pub never_touch: Vec<String>,
}

impl Default for ScanOpts {
    fn default() -> Self {
        Self { downloads_days: 90, never_touch: Vec::new() }
    }
}

const DAY_MS: u64 = 86_400_000;
const TEMP_MIN_AGE_H: u32 = 24;
/// "Edited" = modified more than this long after it was created (a download is written once).
const EDIT_SLACK_MS: u64 = 10 * 60 * 1000;
const COMPRESSIBLE: &[&str] = &["csv", "tsv", "json", "txt", "log", "xml", "kml", "geojson", "sql", "html", "htm", "md", "ndjson", "nmea"];
const COMPRESS_MIN_BYTES: u64 = 100 * MB;
/// NTFS (LZNT1) on CSV/JSON-like data saved ~75 % in practice (15.3 GB → 3.7 GB). Count 70 %.
const COMPRESS_SAVING: f64 = 0.70;

fn item(path: &Path, bytes: u64) -> Item {
    let modified = std::fs::symlink_metadata(path).ok().and_then(|m| m.modified().ok()).map(unix_ms);
    Item { path: path.to_string_lossy().into_owned(), bytes, modified, note: None }
}

fn sorted(mut items: Vec<Item>) -> Vec<Item> {
    items.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    items
}

fn children(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).map(|rd| rd.filter_map(|e| e.ok().map(|e| e.path())).collect()).unwrap_or_default()
}

fn ext_of(p: &Path) -> String {
    p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

/// Cache folders that exist, measured (only content older than `min_age_h`).
fn cache_finding(id: &str, cat: Category, title: &str, detail: &str, dirs: Vec<PathBuf>, min_age_h: u32) -> Option<Finding> {
    let items: Vec<Item> = dirs
        .par_iter()
        .filter(|d| d.is_dir())
        .map(|d| item(d, size_of_contents_older_than(d, min_age_h as u64 * 3_600_000)))
        .filter(|i| i.bytes > 0)
        .collect();
    let bytes = items.iter().map(|i| i.bytes).sum();
    (bytes > 0).then(|| Finding {
        id: id.into(),
        category: cat,
        title: title.into(),
        detail: detail.into(),
        risk: Risk::Safe,
        bytes,
        estimated: false,
        items: sorted(items),
        action: Action::DeleteContents { min_age_hours: min_age_h },
        auto: true,
    })
}

// ================================================================ caches

pub fn caches(env: &Env) -> Vec<Finding> {
    let mut out = Vec::new();
    out.extend(cache_finding(
        "temp",
        Category::Caches,
        "Temporary files",
        "Files apps left in your Temp folder. Anything touched in the last 24 hours is kept, in case it's still in use.",
        vec![env.temp.clone()],
        TEMP_MIN_AGE_H,
    ));

    let mut browser = Vec::new();
    for root in [
        env.local.join(r"Google\Chrome\User Data"),
        env.local.join(r"Microsoft\Edge\User Data"),
        env.local.join(r"BraveSoftware\Brave-Browser\User Data"),
    ] {
        for profile in children(&root).into_iter().filter(|p| p.is_dir()) {
            for sub in ["Cache", "Code Cache", "GPUCache", r"Service Worker\CacheStorage"] {
                browser.push(profile.join(sub));
            }
        }
    }
    out.extend(cache_finding(
        "browser-cache",
        Category::Caches,
        "Browser caches",
        "Cached web pages and scripts from Chrome, Edge and Brave. Sites load them again when needed, and you stay signed in.",
        browser,
        0,
    ));

    out.extend(cache_finding(
        "app-cache",
        Category::Caches,
        "Crash dumps and shader caches",
        "Crash reports, graphics shader caches and the old Internet cache. All of it is rebuilt automatically.",
        vec![env.local.join("CrashDumps"), env.local.join("D3DSCache"), env.local.join(r"Microsoft\Windows\INetCache"), env.local.join(r"Microsoft\Windows\WER\ReportArchive")],
        0,
    ));

    out.extend(cache_finding(
        "dev-cache",
        Category::Developer,
        "Package manager caches",
        "npm, pip, Yarn and Gradle download caches. Packages are downloaded again the next time a build needs them.",
        vec![
            env.local.join("npm-cache"),
            env.roaming.join("npm-cache"),
            env.local.join(r"pip\cache"),
            env.local.join(r"Yarn\Cache"),
            env.profile.join(r".gradle\caches"),
            env.profile.join(r".gradle\daemon"),
            env.profile.join(r".gradle\wrapper\dists"),
        ],
        0,
    ));

    if env.real {
        if let Some(bytes) = recycle_bin_bytes(&env.system_drive).filter(|b| *b > 0) {
            out.push(Finding {
                id: "recycle-bin".into(),
                category: Category::Caches,
                title: "Recycle Bin".into(),
                detail: "Files you already deleted. They still use space on the drive until the Recycle Bin is emptied.".into(),
                risk: Risk::Safe,
                bytes,
                estimated: false,
                items: vec![],
                action: Action::EmptyRecycleBin,
                auto: true,
            });
        }
    }
    out
}

pub fn recycle_bin_bytes(drive: &Path) -> Option<u64> {
    use crate::util::WideNull;
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::{SHQueryRecycleBinW, SHQUERYRBINFO};
    let w = drive.as_os_str().encode_wide_null();
    let mut info = SHQUERYRBINFO { cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    unsafe { SHQueryRecycleBinW(PCWSTR(w.as_ptr()), &mut info).ok()? };
    Some(info.i64Size.max(0) as u64)
}

// ================================================================ downloads

struct DlFile {
    path: PathBuf,
    bytes: u64,
    /// The file's own creation time: used to decide whether it was edited.
    created: u64,
    modified: u64,
    /// When it landed in Downloads (≥ creation of the folders above it): used for its age only.
    arrived: u64,
}

impl DlFile {
    fn last_seen(&self) -> u64 {
        self.created.max(self.modified).max(self.arrived)
    }
    fn edited(&self) -> bool {
        self.modified > self.created + EDIT_SLACK_MS
    }
}

fn file_hash(path: &Path) -> Option<u64> {
    use std::hash::Hasher;
    let mut f = std::fs::File::open(path).ok()?;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        h.write(&buf[..n]);
    }
    Some(h.finish())
}

pub fn downloads(env: &Env, opts: &ScanOpts) -> Vec<Finding> {
    // Files extracted from an archive keep the archive's old timestamps (a repack from 2019 extracted
    // yesterday says "created 2019"). The folders they were extracted into are new, though, so a file
    // "arrived" no earlier than the newest folder above it inside Downloads.
    let mut dir_created: HashMap<PathBuf, u64> = HashMap::new();
    let mut files: Vec<DlFile> = Vec::new();
    for e in WalkDir::new(&env.downloads).follow_links(false).into_iter().filter_map(Result::ok) {
        let Ok(m) = e.metadata() else { continue };
        let created = m.created().map(unix_ms).unwrap_or(0);
        if e.file_type().is_dir() {
            if e.depth() > 0 {
                let parent = e.path().parent().and_then(|p| dir_created.get(p)).copied().unwrap_or(0);
                dir_created.insert(e.path().to_path_buf(), created.max(parent));
            }
        } else if e.file_type().is_file() {
            let arrived = e.path().parent().and_then(|p| dir_created.get(p)).copied().unwrap_or(0);
            files.push(DlFile { bytes: m.len(), created, modified: m.modified().map(unix_ms).unwrap_or(0), arrived, path: e.into_path() });
        }
    }
    let cutoff = now_ms().saturating_sub(opts.downloads_days * DAY_MS);
    let mut taken = std::collections::HashSet::<PathBuf>::new();
    let mut out = Vec::new();
    let finding = |id: &str, title: &str, detail: String, items: Vec<Item>| -> Option<Finding> {
        let bytes: u64 = items.iter().map(|i| i.bytes).sum();
        (bytes > 0).then(|| Finding {
            id: id.into(),
            category: Category::Downloads,
            title: title.into(),
            detail,
            risk: Risk::Review,
            bytes,
            estimated: false,
            items: sorted(items),
            action: Action::RemoveUserFiles,
            auto: true,
        })
    };

    // 1. exact duplicates (keep the copy with the shortest name)
    let mut by_size: HashMap<u64, Vec<&DlFile>> = HashMap::new();
    for f in files.iter().filter(|f| f.bytes >= 100 * 1024) {
        by_size.entry(f.bytes).or_default().push(f);
    }
    let groups: Vec<Vec<&DlFile>> = by_size.into_values().filter(|g| g.len() > 1).collect();
    let mut dups = Vec::new();
    for g in groups {
        let mut by_hash: HashMap<u64, Vec<&DlFile>> = HashMap::new();
        for (h, f) in g.par_iter().filter_map(|f| file_hash(&f.path).map(|h| (h, *f))).collect::<Vec<_>>() {
            by_hash.entry(h).or_default().push(f);
        }
        for mut same in by_hash.into_values().filter(|v| v.len() > 1) {
            same.sort_by_key(|f| (f.path.file_name().map(|n| n.len()).unwrap_or(0), f.path.as_os_str().len()));
            let keep = same[0].path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            for f in &same[1..] {
                let mut it = item(&f.path, f.bytes);
                it.note = Some(format!("same content as {keep}"));
                taken.insert(f.path.clone());
                dups.push(it);
            }
        }
    }
    out.extend(finding("dl-duplicates", "Duplicate downloads", "Files with exactly the same content as another download. One copy of each is kept.".into(), dups));

    // 2. archives that were already extracted next to themselves
    let extracted: Vec<Item> = files
        .iter()
        .filter(|f| !taken.contains(&f.path) && matches!(ext_of(&f.path).as_str(), "zip" | "7z" | "rar"))
        .filter(|f| {
            let dir = f.path.with_extension("");
            dir.is_dir() && WalkDir::new(&dir).into_iter().filter_map(Result::ok).any(|e| e.file_type().is_file())
        })
        .map(|f| {
            let mut it = item(&f.path, f.bytes);
            it.note = Some("extracted folder is next to it".into());
            it
        })
        .collect();
    taken.extend(extracted.iter().map(|i| PathBuf::from(&i.path)));
    out.extend(finding("dl-extracted", "Archives you already extracted", "Zip/7z/rar files whose extracted folder sits right next to them.".into(), extracted));

    // 3. old installers
    let installers: Vec<Item> = files
        .iter()
        .filter(|f| !taken.contains(&f.path) && matches!(ext_of(&f.path).as_str(), "exe" | "msi" | "msix" | "appx" | "msixbundle"))
        .filter(|f| f.last_seen() < now_ms().saturating_sub(30 * DAY_MS))
        .map(|f| item(&f.path, f.bytes))
        .collect();
    taken.extend(installers.iter().map(|i| PathBuf::from(&i.path)));
    out.extend(finding("dl-installers", "Old installers", "Setup files older than 30 days. The apps stay installed, and installers can be downloaded again.".into(), installers));

    // 4. old and never edited / 5. edited (protected)
    let (mut never, mut edited) = (Vec::new(), Vec::new());
    for f in files.iter().filter(|f| !taken.contains(&f.path) && f.last_seen() < cutoff) {
        if f.edited() {
            edited.push(item(&f.path, f.bytes));
        } else {
            never.push(item(&f.path, f.bytes));
        }
    }
    out.extend(finding(
        "dl-old",
        "Old downloads you never edited",
        format!("Downloaded more than {} days ago and never saved again: things you opened once to look at. Files you edited are protected.", opts.downloads_days),
        never,
    ));
    let eb: u64 = edited.iter().map(|i| i.bytes).sum();
    if eb > 0 {
        out.push(Finding {
            id: "dl-edited".into(),
            category: Category::Downloads,
            title: "Old downloads you edited (protected)".into(),
            detail: "These were changed after downloading, so Headroom leaves them alone.".into(),
            risk: Risk::Info,
            bytes: eb,
            estimated: false,
            items: sorted(edited),
            action: Action::None,
            auto: false,
        });
    }
    out
}

// ================================================================ compression

fn is_compressed(m: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    m.file_attributes() & 0x800 != 0 // FILE_ATTRIBUTE_COMPRESSED
}

/// Folders (two levels below Documents/Desktop) holding ≥ 100 MB of uncompressed text-like data.
pub fn compression(env: &Env) -> Vec<Finding> {
    let mut per_folder: HashMap<PathBuf, u64> = HashMap::new();
    for root in [&env.documents, &env.desktop] {
        for e in WalkDir::new(root).follow_links(false).into_iter().filter_map(Result::ok) {
            if !e.file_type().is_file() || !COMPRESSIBLE.contains(&ext_of(e.path()).as_str()) {
                continue;
            }
            let Ok(m) = e.metadata() else { continue };
            if is_compressed(&m) {
                continue;
            }
            let rel = e.path().strip_prefix(root).unwrap_or(e.path());
            let mut comps = rel.components();
            let bucket = match (comps.next(), comps.next(), comps.next()) {
                (Some(a), Some(b), Some(_)) => root.join(a).join(b),
                (Some(a), Some(_), None) => root.join(a),
                _ => continue, // loose files directly in Documents: leave them
            };
            *per_folder.entry(bucket).or_default() += m.len();
        }
    }
    let items: Vec<Item> = per_folder
        .into_iter()
        .filter(|(_, b)| *b >= COMPRESS_MIN_BYTES)
        .map(|(p, b)| {
            let mut it = item(&p, (b as f64 * COMPRESS_SAVING) as u64);
            it.note = Some(format!("{} of CSV/JSON/text", crate::util::fmt_gb(b)));
            it
        })
        .collect();
    let bytes: u64 = items.iter().map(|i| i.bytes).sum();
    if bytes == 0 {
        return vec![];
    }
    vec![Finding {
        id: "compress".into(),
        category: Category::Compression,
        title: "Compress data folders".into(),
        detail: "Big folders of CSV, JSON and text. Windows NTFS compression typically shrinks these 3–4×. Every file stays exactly where it is and opens as usual.".into(),
        risk: Risk::Safe,
        bytes,
        estimated: true,
        items: sorted(items),
        action: Action::Compress,
        auto: true,
    }]
}

// ================================================================ search index

pub fn search_index(env: &Env) -> Vec<Finding> {
    let dir = env.program_data.join(r"Microsoft\Search\Data\Applications\Windows");
    let bytes: u64 = ["Windows.db", "Windows-gather.db", "Windows-usn.db"].iter().map(|f| size_of(&dir.join(f))).sum();
    if bytes < 4 * GB {
        return vec![];
    }
    vec![Finding {
        id: "search-index".into(),
        category: Category::SearchIndex,
        title: "Oversized Windows Search index".into(),
        detail: "The search index has grown far beyond its usual 1–3 GB, typically from indexing the contents of thousands of CSV/JSON files. Rebuilding it starts it fresh, and your Downloads folder is excluded from content indexing so it doesn't grow back. Start-menu search is incomplete for a few hours while it rebuilds.".into(),
        risk: Risk::Admin,
        bytes: bytes.saturating_sub(GB),
        estimated: true,
        items: vec![item(&dir.join("Windows.db"), bytes)],
        action: Action::Admin { task: AdminTask::RebuildSearchIndex },
        auto: true,
    }]
}

// ================================================================ developer

pub fn developer(env: &Env) -> Vec<Finding> {
    let mut out = Vec::new();

    for vhdx in [env.local.join(r"Docker\wsl\disk\docker_data.vhdx"), env.local.join(r"Docker\wsl\data\ext4.vhdx")] {
        let size = size_of(&vhdx);
        if size >= GB {
            out.push(Finding {
                id: "docker-vhdx".into(),
                category: Category::Developer,
                title: "Compact Docker's virtual disk".into(),
                detail: "Docker's disk file grows but never shrinks on its own. Compacting it returns the unused space. Docker and WSL are stopped for a minute while it runs. Your containers and images are kept.".into(),
                risk: Risk::Admin,
                bytes: size * 15 / 100,
                estimated: true,
                items: vec![item(&vhdx, size)],
                action: Action::Admin { task: AdminTask::CompactVhdx { path: vhdx.to_string_lossy().into_owned() } },
                auto: true,
            });
            break;
        }
    }

    let avd_dir = env.profile.join(r".android\avd");
    let avds: Vec<Item> = children(&avd_dir)
        .into_iter()
        .filter(|p| p.is_dir() && ext_of(p) == "avd")
        .map(|p| {
            let mut it = item(&p, size_of(&p));
            it.note = Some("Android emulator. Can be recreated in Android Studio".into());
            it
        })
        .collect();
    let ab: u64 = avds.iter().map(|i| i.bytes).sum();
    if ab > 0 {
        out.push(Finding {
            id: "android-avd".into(),
            category: Category::Developer,
            title: "Android emulators".into(),
            detail: "Virtual devices from Android Studio. Delete the ones you don't use; they can be recreated any time.".into(),
            risk: Risk::Review,
            bytes: ab,
            estimated: false,
            items: sorted(avds),
            action: Action::RemoveUserFiles,
            auto: false,
        });
    }

    // WSL distros: report only, never touched
    let mut wsl = Vec::new();
    for root in [env.local.join("Packages"), env.local.join("wsl")] {
        for d in children(&root) {
            for cand in [d.join(r"LocalState\ext4.vhdx"), d.join("ext4.vhdx")] {
                let s = size_of(&cand);
                if s > 0 {
                    wsl.push(item(&cand, s));
                }
            }
        }
    }
    let wb: u64 = wsl.iter().map(|i| i.bytes).sum();
    if wb > 0 {
        out.push(Finding {
            id: "wsl".into(),
            category: Category::Developer,
            title: "WSL Linux distros (not touched)".into(),
            detail: "Your Linux environments under WSL. Headroom never removes these. To reclaim space, clean up inside the distro, then compact its disk.".into(),
            risk: Risk::Info,
            bytes: wb,
            estimated: false,
            items: sorted(wsl),
            action: Action::None,
            auto: false,
        });
    }

    if env.real {
        let pkg = env.program_data.join(r"Microsoft\VisualStudio\Packages");
        let cache: u64 = children(&pkg)
            .par_iter()
            .filter(|p| !p.file_name().map(|n| n.to_string_lossy().starts_with('_')).unwrap_or(true))
            .map(|p| size_of(p))
            .sum();
        if cache >= 200 * MB {
            out.push(Finding {
                id: "vs-cache".into(),
                category: Category::Developer,
                title: "Visual Studio installer cache".into(),
                detail: "Copies of Visual Studio setup packages. Installed Visual Studio keeps working; modifying or repairing it later downloads packages again.".into(),
                risk: Risk::Admin,
                bytes: cache,
                estimated: false,
                items: vec![item(&pkg, cache)],
                action: Action::Admin { task: AdminTask::VsPackageCache },
                auto: true,
            });
        }

        let mut installs = Vec::new();
        for pf in [env.system_drive.join("Program Files"), env.system_drive.join("Program Files (x86)")] {
            for ver in children(&pf.join("Microsoft Visual Studio")) {
                for edition in children(&ver).into_iter().filter(|e| e.join(r"Common7").is_dir() || e.join("VC").is_dir()) {
                    installs.push(edition);
                }
            }
        }
        if installs.len() > 1 {
            let items: Vec<Item> = installs.par_iter().map(|p| item(p, size_of(p))).collect();
            let b = items.iter().map(|i| i.bytes).sum();
            out.push(Finding {
                id: "vs-installs".into(),
                category: Category::Developer,
                title: format!("{} Visual Studio installations", items.len()),
                detail: "Several Visual Studio versions or Build Tools are installed. If you only use one, uninstall the others from Visual Studio Installer. (VS Code is a different app and isn't affected.)".into(),
                risk: Risk::Info,
                bytes: b,
                estimated: false,
                items: sorted(items),
                action: Action::None,
                auto: false,
            });
        }
    }
    out
}

// ================================================================ system

pub fn system(env: &Env) -> Vec<Finding> {
    let mut out = Vec::new();
    let admin = |id: &str, title: &str, detail: &str, bytes: u64, estimated: bool, items: Vec<Item>, task: AdminTask, auto: bool| Finding {
        id: id.into(),
        category: Category::System,
        title: title.into(),
        detail: detail.into(),
        risk: Risk::Admin,
        bytes,
        estimated,
        items,
        action: Action::Admin { task },
        auto,
    };

    let wu = env.windir.join(r"SoftwareDistribution\Download");
    let wub = size_of(&wu);
    if wub >= 100 * MB {
        out.push(admin("win-update", "Windows Update downloads", "Update files that were already installed. Windows downloads anything it still needs.", wub, false, vec![item(&wu, wub)], AdminTask::WindowsUpdateCache, true));
    }
    let wt = env.windir.join("Temp");
    let wtb = size_of(&wt);
    if wtb >= 100 * MB {
        out.push(admin("win-temp", "Windows temporary files", "System-wide temporary files. Files in use are skipped.", wtb, false, vec![item(&wt, wtb)], AdminTask::WindowsTemp, true));
    }
    if env.real {
        out.push(admin(
            "component-store",
            "Clean up old Windows components",
            "Removes superseded Windows update components (DISM /StartComponentCleanup). Usually 0.5–3 GB. Can take several minutes.",
            GB,
            true,
            vec![],
            AdminTask::ComponentCleanup,
            true,
        ));
    }

    let hib = env.system_drive.join("hiberfil.sys");
    let hb = std::fs::metadata(&hib).map(|m| m.len()).unwrap_or(0);
    if hb >= GB {
        out.push(admin(
            "hibernation",
            "Turn off hibernation",
            "Frees the hibernation file (about the size of your RAM). This also disables Hibernate and Fast Startup. Sleep keeps working. Never selected automatically.",
            hb,
            false,
            vec![item(&hib, hb)],
            AdminTask::DisableHibernation,
            false,
        ));
    }

    let pf = env.system_drive.join("pagefile.sys");
    let pb = std::fs::metadata(&pf).map(|m| m.len()).unwrap_or(0);
    if pb > 12 * GB {
        out.push(Finding {
            id: "pagefile".into(),
            category: Category::System,
            title: "Large page file".into(),
            detail: "The page file is bigger than most PCs with 16 GB+ of RAM need. In System → About → Advanced system settings → Performance → Virtual memory, a fixed 8 GB is a common, safe choice.".into(),
            risk: Risk::Info,
            bytes: pb,
            estimated: false,
            items: vec![item(&pf, pb)],
            action: Action::None,
            auto: false,
        });
    }

    let old = env.system_drive.join("Windows.old");
    if old.is_dir() {
        out.push(Finding {
            id: "windows-old".into(),
            category: Category::System,
            title: "Previous Windows installation".into(),
            detail: "Windows.old lets you roll back a Windows upgrade. Remove it from Settings → System → Storage → Temporary files → \"Previous Windows installation(s)\".".into(),
            risk: Risk::Info,
            bytes: size_of(&old),
            estimated: false,
            items: vec![],
            action: Action::None,
            auto: false,
        });
    }
    out
}

/// Run every detector (in parallel). `progress` receives a label as each one finishes.
pub fn run_all(env: &Env, opts: &ScanOpts, progress: &(dyn Fn(&str) + Sync)) -> Vec<Finding> {
    type Det<'a> = (&'static str, Box<dyn Fn() -> Vec<Finding> + Sync + Send + 'a>);
    let dets: Vec<Det> = vec![
        ("Caches", Box::new(|| caches(env))),
        ("Downloads", Box::new(|| downloads(env, opts))),
        ("Data folders", Box::new(|| compression(env))),
        ("Search index", Box::new(|| search_index(env))),
        ("Developer tools", Box::new(|| developer(env))),
        ("Windows", Box::new(|| system(env))),
    ];
    let guard = crate::guard::Guard::new(env, &opts.never_touch);
    let mut all: Vec<Finding> = dets
        .par_iter()
        .flat_map(|(label, f)| {
            let r = f();
            progress(label);
            r
        })
        .collect();
    // user "never touch" rules apply to findings too, not only at execution time
    for f in all.iter_mut().filter(|f| matches!(f.action, Action::RemoveUserFiles | Action::DeleteContents { .. } | Action::Compress)) {
        let contents_only = matches!(f.action, Action::DeleteContents { .. });
        // for "delete contents" the folder itself stays, so check what's inside it
        f.items.retain(|i| {
            let p = Path::new(&i.path);
            guard.check(&if contents_only { p.join("x") } else { p.to_path_buf() }).is_ok()
        });
        f.bytes = f.items.iter().map(|i| i.bytes).sum();
    }
    all.retain(|f| f.bytes >= 10 * MB); // below that it's noise in a list about gigabytes
    all.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    all
}
