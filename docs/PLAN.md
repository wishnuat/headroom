# Headroom: Product Plan

> "I need 110 GB for GTA V." Headroom finds it, starting with the safest space, and never deletes what you'd miss.

## Problem

When a disk fills up, people either buy a bigger SSD or delete things at random. Existing tools split the job:

| Tool | Does | Doesn't |
|---|---|---|
| WizTree / TreeSize / SpaceSniffer | Show *where* space goes | Say what is *safe* to remove |
| Storage Sense / PC Manager / CCleaner / BleachBit | Clear temp files and browser caches | Know about Docker disks, Gradle/npm caches, duplicate Visual Studio installs, a 20 GB search index, or reports you downloaded once and forgot |
| CompactGUI | NTFS compression for games | Find data folders that would shrink 4× |

Headroom came out of a real cleanup session on a 512 GB laptop that went from **35.9 GB to 152.7 GB free** without a
new SSD. The MVP turns what worked there into a tool, along with the safety rules that came out of it.

## Who it's for

| Persona | Moment |
|---|---|
| Gamer | "The installer says 110 GB. I have 36." |
| Office / data worker | Years of downloaded reports, CSV exports and meeting recordings |
| Developer | Docker, WSL, Android emulators, Gradle and npm caches, several Visual Studio versions |

## Principles

1. **Goal first.** The user states a target ("free 80 GB"). Headroom builds a plan that reaches it with the
   lowest-risk actions first, and stops when the target is met
2. **Never surprise.** Every action shows exactly what it touches before running, with a risk label:
   `Safe` (regenerable), `Review` (your files, sensible defaults), `Admin` (needs elevation)
3. **Make people think twice.** Removing user files (Review tier) asks for **two confirmations**: first "Are you
   sure? These files will be permanently deleted", then a choice between **Delete permanently** and **Move to
   Recycle Bin**. The second dialog states how much space stays used until the Recycle Bin is emptied. Caches that
   apps rebuild on their own are deleted after a single confirmation. Every run writes a CSV log of what was removed
4. **Protect what matters.** Built-in and user-defined "never touch" rules (e.g. a WSL distro, a PRIVATE folder).
   Files that were edited after download are protected automatically
5. **One elevation.** All admin actions in a plan run together behind a single UAC prompt

## MVP scope

| # | Capability | Acceptance criteria |
|---|---|---|
| 1 | Scan | Scans the system drive and user profile in parallel. Reports free space, the largest folders and every finding with its size. A full scan of a typical user profile takes < 60 s, with progress shown |
| 2 | Goal planner | Enter "free N GB" (or "make room for N GB"). Findings are ordered Safe → Review → Admin, then by GB per item, and pre-checked until the goal is reached. A live total shows how close the plan gets |
| 3 | Safe caches | User/Windows temp, browser caches (Chrome, Edge), npm/pip/Gradle caches, crash dumps, Recycle Bin |
| 4 | Downloads triage | Files in Downloads older than N days (default 90) and **never edited** (modified ≈ created). Edited files are listed separately as protected. Also exact duplicates, archives that were already extracted, and old installers |
| 5 | Compression advisor | Finds folders dominated by compressible data (csv, json, txt, log, xml…). Estimates the saving by sampling, then applies NTFS compression. Files stay fully usable |
| 6 | Search-index health | Detects an oversized `Windows.db` (> 4 GB). Offers to rebuild it and to exclude raw-data folders from content indexing |
| 7 | Developer & system | Docker `docker_data.vhdx` compaction (via diskpart), WSL disks (report only), Android AVDs, extra Visual Studio installs and the VS package cache, Windows Update cache, component store cleanup (DISM), pagefile advice |
| 8 | Two-step confirmation & log | Review-tier removals need two confirmations (permanent warning, then permanent vs Recycle Bin with the space impact). Every run writes a CSV log (path, size, action, time) |
| 9 | Report | Before/after summary: "35.9 GB → 152.7 GB free", per category |

### Non-goals (MVP)
Registry "cleaning", startup-app management, scheduled cleaning, other drives besides the system drive (the scan
works anywhere, but actions target the user profile and system drive), and macOS/Linux.

## Architecture

```
React UI (Tauri)
  Scan ▸ Findings by category ▸ Plan (goal bar) ▸ Review ▸ Run ▸ Report
        │ invoke / Channel<ScanEvent | RunEvent>
Rust core
  scanner     walkdir + rayon, size tree, timestamps
  detectors   one module per finding type → Finding { id, title, risk, bytes, items[], action }
  planner     greedy by (risk, bytes) to reach the goal; pure function, unit-tested
  executor    delete / recycle / compress (FSCTL_SET_COMPRESSION) / admin batch
  admin       writes one elevated PowerShell batch, runs it with a single UAC prompt, reads back its JSON result
  guard       never-touch rules + system path deny-list, checked before *every* filesystem action
```

### Safety design
- **Deny-list in the executor, not the UI.** `guard::allowed(path)` refuses `C:\Windows`, `Program Files` (except
  known VS paths through their uninstaller), and anything outside the finding's root. Every action passes through it
- **Dry-run is the same code path.** The executor takes `dry_run: bool`, and tests run every detector and action
  against a generated fixture tree
- **Recycle Bin** uses the shell (`SHFileOperationW` + `FOF_ALLOWUNDO`), so restores work from Explorer as usual

## Risks

| Risk | Mitigation |
|---|---|
| Deleting something important | Two confirmations for user files (with a Recycle Bin option), the "edited" heuristic, never-touch rules, previews, deny-list tests |
| Heuristic misfires (a file copied into Downloads looks "never edited") | Only applies to files older than N days. Shown in the Review tier with a per-file list, never pre-checked beyond the goal |
| Admin actions failing halfway | Admin batch is idempotent. Each step reports success or failure separately in the result JSON |
| Locked files (open in Excel) | Skipped and reported, never forced |
| Antivirus flagging an unsigned cleaner | Documented. No code injection or service install; uses only documented APIs and built-in tools |

## Milestones

1. Core: scanner, finding model, guard, planner (+ fixture-tree tests)
2. Detectors: caches, Downloads triage, compression, search index, developer/system
3. Executor: delete, recycle, compress, admin batch, log
4. UI: scan → findings → goal plan → review → run → report
5. Polish: README, demo video, release
