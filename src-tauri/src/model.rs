//! Shared types: findings, risks, actions.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const GB: u64 = 1024 * 1024 * 1024;
pub const MB: u64 = 1024 * 1024;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "camelCase")]
pub enum Risk {
    /// Regenerable data (caches, temp). Deleted after one confirmation.
    Safe,
    /// System or tool data that needs administrator rights; regenerable or reversible.
    Admin,
    /// The user's own files. Two confirmations; Recycle Bin or permanent.
    Review,
    /// Information only, nothing to run.
    Info,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum Category {
    Caches,
    Downloads,
    Compression,
    SearchIndex,
    Developer,
    System,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Action {
    /// Delete these files, or the *contents* of these folders (the folders themselves stay).
    /// Files modified within `min_age_hours` are skipped (likely in use).
    DeleteContents { min_age_hours: u32 },
    /// Remove the user's own files or folders (Recycle Bin or permanent, chosen at run time).
    RemoveUserFiles,
    /// NTFS-compress these folders (files stay usable).
    Compress,
    EmptyRecycleBin,
    /// Runs inside the single elevated batch.
    Admin { task: AdminTask },
    /// Nothing to execute.
    None,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
#[serde(tag = "task", rename_all = "camelCase")]
pub enum AdminTask {
    WindowsUpdateCache,
    WindowsTemp,
    ComponentCleanup,
    RebuildSearchIndex,
    VsPackageCache,
    DisableHibernation,
    CompactVhdx { path: String },
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub path: String,
    pub bytes: u64,
    /// unix ms
    pub modified: Option<u64>,
    pub note: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub id: String,
    pub category: Category,
    pub title: String,
    pub detail: String,
    pub risk: Risk,
    /// Expected space gained (for compression: the estimated saving, not the size).
    pub bytes: u64,
    /// True when `bytes` is an estimate rather than a measured size.
    pub estimated: bool,
    pub items: Vec<Item>,
    pub action: Action,
    /// May the goal planner pick this on its own? False for things that change how Windows behaves.
    pub auto: bool,
}

impl Finding {
    pub fn actionable(&self) -> bool {
        self.risk != Risk::Info && self.action != Action::None && self.bytes > 0
    }
}

/// Where things live. Detectors only ever look under these paths, so tests can point them at a fake tree.
#[derive(Clone, Debug)]
pub struct Env {
    /// False for fake trees: system-wide queries (Recycle Bin, search index, VS installs) are skipped.
    pub real: bool,
    pub profile: PathBuf,
    pub local: PathBuf,
    pub roaming: PathBuf,
    pub temp: PathBuf,
    pub downloads: PathBuf,
    pub documents: PathBuf,
    pub desktop: PathBuf,
    pub program_data: PathBuf,
    pub windir: PathBuf,
    pub system_drive: PathBuf,
}

impl Env {
    pub fn current() -> Self {
        let var = |k: &str, d: &str| std::env::var_os(k).map(PathBuf::from).unwrap_or_else(|| PathBuf::from(d));
        let profile = var("USERPROFILE", r"C:\Users\Default");
        let downloads = crate::util::known_folder_downloads().unwrap_or_else(|| profile.join("Downloads"));
        let system_drive = PathBuf::from(format!("{}\\", std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into())));
        Self {
            real: true,
            local: var("LOCALAPPDATA", ""),
            roaming: var("APPDATA", ""),
            temp: std::env::temp_dir(),
            documents: profile.join("Documents"),
            desktop: profile.join("Desktop"),
            downloads,
            program_data: var("ProgramData", r"C:\ProgramData"),
            windir: var("windir", r"C:\Windows"),
            system_drive,
            profile,
        }
    }

    /// A self-contained fake layout under `root` (tests and dry runs).
    pub fn fake(root: &Path) -> Self {
        let profile = root.join("Users").join("tester");
        Self {
            real: false,
            local: profile.join("AppData").join("Local"),
            roaming: profile.join("AppData").join("Roaming"),
            temp: profile.join("AppData").join("Local").join("Temp"),
            downloads: profile.join("Downloads"),
            documents: profile.join("Documents"),
            desktop: profile.join("Desktop"),
            program_data: root.join("ProgramData"),
            windir: root.join("Windows"),
            system_drive: root.to_path_buf(),
            profile,
        }
    }
}
