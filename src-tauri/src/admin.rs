//! Administrator tasks. They are written into ONE PowerShell script, run elevated behind a single UAC prompt,
//! and report per-task results as JSON. Scripts only contain fixed commands; the one dynamic value (a Docker
//! .vhdx path) is validated before it is written.

use crate::model::{AdminTask, Env};
use serde::Deserialize;
use std::path::Path;

#[derive(Deserialize, Debug, Clone)]
pub struct AdminResult {
    pub task: AdminTask,
    pub ok: bool,
    #[serde(default)]
    pub freed: u64,
    pub error: Option<String>,
}

fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// Only a .vhdx under %LOCALAPPDATA%\Docker may be compacted.
pub fn valid_vhdx(env: &Env, path: &str) -> bool {
    let p = Path::new(path);
    let lower = path.to_lowercase();
    let docker = env.local.join("Docker").to_string_lossy().to_lowercase();
    p.is_absolute() && lower.ends_with(".vhdx") && lower.starts_with(&format!("{docker}\\")) && !path.contains("..") && !path.contains(['"', '\n', '\r'])
}

fn task_body(env: &Env, t: &AdminTask) -> Result<String, String> {
    let win = ps_quote(&env.windir.to_string_lossy());
    Ok(match t {
        AdminTask::WindowsUpdateCache => format!(
            "Stop-Service wuauserv,bits -Force -ErrorAction SilentlyContinue; Remove-Item (Join-Path {win} 'SoftwareDistribution\\Download\\*') -Recurse -Force -ErrorAction SilentlyContinue; Start-Service wuauserv,bits -ErrorAction SilentlyContinue"
        ),
        AdminTask::WindowsTemp => format!("Get-ChildItem (Join-Path {win} 'Temp') -Force -ErrorAction SilentlyContinue | Remove-Item -Recurse -Force -ErrorAction SilentlyContinue"),
        AdminTask::ComponentCleanup => "Dism.exe /Online /Cleanup-Image /StartComponentCleanup /Quiet | Out-Null; if ($LASTEXITCODE -ne 0 -and $LASTEXITCODE -ne 3010) { throw \"DISM exit code $LASTEXITCODE (a restart may be pending)\" }".into(),
        AdminTask::RebuildSearchIndex => "$db = Join-Path $env:ProgramData 'Microsoft\\Search\\Data\\Applications\\Windows'; Stop-Service WSearch -Force; Start-Sleep 2; Set-ItemProperty 'HKLM:\\SOFTWARE\\Microsoft\\Windows Search' -Name SetupCompletedSuccessfully -Value 0 -Type DWord; Remove-Item (Join-Path $db 'Windows.db'),(Join-Path $db 'Windows-gather.db'),(Join-Path $db 'Windows-usn.db') -Force -ErrorAction SilentlyContinue; Start-Service WSearch".into(),
        AdminTask::VsPackageCache => "New-Item 'HKLM:\\SOFTWARE\\Policies\\Microsoft\\VisualStudio\\Setup' -Force | Out-Null; Set-ItemProperty 'HKLM:\\SOFTWARE\\Policies\\Microsoft\\VisualStudio\\Setup' -Name KeepDownloadedPayloads -Value 0 -Type DWord; Get-ChildItem (Join-Path $env:ProgramData 'Microsoft\\VisualStudio\\Packages') -Force | Where-Object { $_.Name -notlike '_*' } | Remove-Item -Recurse -Force -ErrorAction SilentlyContinue".into(),
        AdminTask::DisableHibernation => "powercfg.exe /hibernate off; if ($LASTEXITCODE -ne 0) { throw \"powercfg exit code $LASTEXITCODE\" }".into(),
        AdminTask::CompactVhdx { path } => {
            if !valid_vhdx(env, path) {
                return Err(format!("refusing to compact {path}"));
            }
            let q = ps_quote(path);
            format!(
                "Get-Process 'Docker Desktop','com.docker.backend' -ErrorAction SilentlyContinue | Stop-Process -Force; wsl.exe --shutdown; Start-Sleep 6; $dp = Join-Path $env:TEMP 'headroom-diskpart.txt'; \"select vdisk file=`\"$({q})`\"`nattach vdisk readonly`ncompact vdisk`ndetach vdisk\" | Out-File $dp -Encoding ascii; $o = diskpart.exe /s $dp; Remove-Item $dp -ErrorAction SilentlyContinue; if (-not ($o -match 'successfully compacted')) {{ throw ($o | Select-Object -Last 3) -join ' ' }}"
            )
        }
    })
}

/// The whole elevated script: each task in its own try/catch, measuring free space around it.
pub fn build_script(env: &Env, tasks: &[AdminTask], result_path: &Path) -> Result<String, String> {
    let drive = env.system_drive.to_string_lossy().trim_end_matches('\\').trim_end_matches(':').to_string();
    let mut s = String::from("$ErrorActionPreference = 'Stop'\n$results = @()\n");
    s += &format!("function Free {{ (Get-PSDrive -Name {}).Free }}\n", ps_quote(&drive));
    for t in tasks {
        let body = task_body(env, t)?;
        let task_json = serde_json::to_string(t).unwrap();
        s += &format!(
            "$b = Free\ntry {{ {body}; $results += [pscustomobject]@{{ task = ({tj} | ConvertFrom-Json); ok = $true; freed = [math]::Max(0, (Free) - $b); error = $null }} }} catch {{ $results += [pscustomobject]@{{ task = ({tj} | ConvertFrom-Json); ok = $false; freed = 0; error = \"$_\" }} }}\n",
            tj = ps_quote(&task_json)
        );
    }
    s += &format!("ConvertTo-Json -InputObject @($results) -Depth 4 | Out-File -FilePath {} -Encoding utf8\n", ps_quote(&result_path.to_string_lossy()));
    Ok(s)
}

/// Write the script, run it elevated (one UAC prompt), read back the results.
pub fn run_elevated(env: &Env, tasks: &[AdminTask], dir: &Path) -> Result<Vec<AdminResult>, String> {
    use std::os::windows::process::CommandExt;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let stamp = crate::util::now_ms();
    let script = dir.join(format!("admin-{stamp}.ps1"));
    let result = dir.join(format!("admin-{stamp}.json"));
    std::fs::write(&script, format!("\u{feff}{}", build_script(env, tasks, &result)?)).map_err(|e| e.to_string())?;

    let launcher = format!(
        "try {{ $p = Start-Process powershell.exe -Verb RunAs -Wait -PassThru -WindowStyle Hidden -ArgumentList '-NoProfile','-ExecutionPolicy','Bypass','-File',{}; exit $p.ExitCode }} catch {{ exit 1223 }}",
        ps_quote(&format!("\"{}\"", script.display()))
    );
    let status = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &launcher])
        .creation_flags(0x0800_0000)
        .status()
        .map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&script);
    if status.code() == Some(1223) {
        return Err("Administrator permission was declined, so system steps were skipped.".into());
    }
    let raw = std::fs::read(&result).map_err(|_| "The administrator step didn't report back.".to_string())?;
    let _ = std::fs::remove_file(&result);
    let text = String::from_utf8_lossy(&raw);
    serde_json::from_str::<Vec<AdminResult>>(text.trim_start_matches('\u{feff}')).map_err(|e| format!("Unreadable administrator result: {e}"))
}

/// `attrib +I`: keep a folder (and new files in it) out of Windows Search content indexing.
pub fn exclude_from_content_index(dir: &Path) {
    use std::os::windows::process::CommandExt;
    for args in [vec!["+I".to_string(), dir.to_string_lossy().into_owned()], vec!["+I".into(), format!("{}\\*", dir.display()), "/S".into(), "/D".into()]] {
        let _ = std::process::Command::new("attrib.exe").args(&args).creation_flags(0x0800_0000).status();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env() -> Env {
        Env::fake(Path::new(r"C:\fake"))
    }

    #[test]
    fn vhdx_paths_are_validated() {
        let e = env();
        let ok = e.local.join(r"Docker\wsl\disk\docker_data.vhdx").to_string_lossy().into_owned();
        assert!(valid_vhdx(&e, &ok));
        for bad in [
            r"C:\Windows\System32\config\SYSTEM",
            r"C:\fake\Users\tester\AppData\Local\Docker\..\..\x.vhdx",
            r"C:\fake\Users\tester\AppData\Local\Docker\a.vhdx`nformat",
            r#"C:\fake\Users\tester\AppData\Local\Docker\a".vhdx"#,
            r"C:\fake\Users\tester\Documents\vm.vhdx",
        ] {
            assert!(!valid_vhdx(&e, bad), "{bad}");
        }
    }

    #[test]
    fn script_has_one_guarded_block_per_task_and_writes_results() {
        let e = env();
        let s = build_script(&e, &[AdminTask::WindowsUpdateCache, AdminTask::DisableHibernation], Path::new(r"C:\t\r.json")).unwrap();
        assert_eq!(s.matches("try {").count(), 2);
        assert!(s.contains("powercfg.exe /hibernate off"));
        assert!(s.contains("'C:\\t\\r.json'"));
        let bad = AdminTask::CompactVhdx { path: r"C:\Windows\x.vhdx".into() };
        assert!(build_script(&e, &[bad], Path::new(r"C:\t\r.json")).is_err(), "unsafe path aborts the whole script");
    }

    #[test]
    fn quotes_are_escaped() {
        assert_eq!(ps_quote("it's"), "'it''s'");
    }
}
