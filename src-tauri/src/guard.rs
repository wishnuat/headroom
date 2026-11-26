//! The last line of defence. Every non-admin filesystem action calls [`Guard::check`] for every path,
//! no matter what the UI or the detectors decided.

use crate::model::Env;
use std::path::{Component, Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Guard {
    /// Actions may only touch paths strictly under one of these.
    allowed_roots: Vec<PathBuf>,
    /// Never touch anything under these (system folders + user rules).
    denied: Vec<PathBuf>,
    /// Containers that must never be removed *themselves* (their contents may be).
    containers: Vec<String>,
}

fn norm(p: &Path) -> String {
    let s = p.to_string_lossy().replace('/', "\\").to_lowercase();
    s.trim_end_matches('\\').to_string()
}

fn under(path: &str, root: &str) -> bool {
    path == root || (path.starts_with(root) && path.as_bytes().get(root.len()) == Some(&b'\\'))
}

impl Guard {
    pub fn new(env: &Env, never_touch: &[String]) -> Self {
        let mut denied = vec![
            env.windir.clone(),
            env.system_drive.join("Program Files"),
            env.system_drive.join("Program Files (x86)"),
            env.program_data.clone(),
            env.profile.join("AppData").join("Roaming").join("Microsoft").join("Windows").join("Start Menu"),
        ];
        denied.extend(never_touch.iter().filter(|s| !s.trim().is_empty()).map(PathBuf::from));
        let appdata = env.profile.join("AppData");
        let containers = [
            appdata.clone(),
            appdata.join("Local"),
            appdata.join("Roaming"),
            appdata.join("LocalLow"),
            env.local.clone(),
            env.roaming.clone(),
            env.temp.clone(),
            env.downloads.clone(),
            env.documents.clone(),
            env.desktop.clone(),
        ]
        .iter()
        .map(|p| norm(p))
        .collect();
        Self { allowed_roots: vec![env.profile.clone(), env.temp.clone(), env.downloads.clone()], denied, containers }
    }

    /// Ok(()) if `path` may be modified by a non-admin action.
    pub fn check(&self, path: &Path) -> Result<(), String> {
        if !path.is_absolute() {
            return Err(format!("not an absolute path: {}", path.display()));
        }
        if path.components().any(|c| matches!(c, Component::ParentDir)) {
            return Err(format!("path contains '..': {}", path.display()));
        }
        let p = norm(path);
        if let Some(d) = self.denied.iter().map(|d| norm(d)).find(|d| !d.is_empty() && under(&p, d)) {
            return Err(format!("protected location ({d})"));
        }
        if !self.allowed_roots.iter().any(|r| { let r = norm(r); p != r && under(&p, &r) }) {
            return Err(format!("outside your user folders: {}", path.display()));
        }
        // never a top-level folder of the profile (Documents, Downloads, AppData, .android…)
        let profile = norm(&self.allowed_roots[0]);
        if p.rsplit_once('\\').map(|(parent, _)| parent) == Some(profile.as_str()) {
            return Err(format!("top-level user folder: {}", path.display()));
        }
        if self.containers.contains(&p) {
            return Err(format!("system user folder: {}", path.display()));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env() -> Env {
        Env::fake(Path::new(r"C:\fake"))
    }

    #[test]
    fn allows_files_inside_the_profile() {
        let g = Guard::new(&env(), &[]);
        assert!(g.check(Path::new(r"C:\fake\Users\tester\Downloads\report.xlsx")).is_ok());
        assert!(g.check(Path::new(r"C:\fake\Users\tester\AppData\Local\Temp\x.tmp")).is_ok());
    }

    #[test]
    fn refuses_system_and_outside_paths() {
        let g = Guard::new(&env(), &[]);
        for p in [
            r"C:\fake\Windows\System32\kernel32.dll",
            r"C:\fake\Program Files\App\app.exe",
            r"C:\fake\ProgramData\thing",
            r"C:\fake\Users\other\file.txt",
            r"D:\data\file.txt",
            r"relative\file.txt",
            r"C:\fake\Users\tester\Downloads\..\..\..\Windows\x",
        ] {
            assert!(g.check(Path::new(p)).is_err(), "{p} should be refused");
        }
    }

    #[test]
    fn refuses_top_level_user_folders_and_the_profile_itself() {
        let g = Guard::new(&env(), &[]);
        for p in [
            r"C:\fake\Users\tester",
            r"C:\fake\Users\tester\Documents",
            r"C:\fake\Users\tester\Downloads",
            r"C:\fake\Users\tester\AppData\Local",
            r"C:\fake\Users\tester\AppData\Local\Temp",
            r"C:\fake\Users\tester\AppData\Roaming",
        ] {
            assert!(g.check(Path::new(p)).is_err(), "{p} should be refused");
        }
    }

    #[test]
    fn honours_never_touch_rules_case_insensitively() {
        let g = Guard::new(&env(), &[r"C:\fake\Users\tester\Documents\PRIVATE".into()]);
        assert!(g.check(Path::new(r"c:\FAKE\users\tester\documents\private\id.pdf")).is_err());
        assert!(g.check(Path::new(r"C:\fake\Users\tester\Documents\PRIVATEER\x.txt")).is_ok(), "prefix of a name is not a match");
    }
}
