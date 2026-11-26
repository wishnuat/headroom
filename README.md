# Headroom

[![CI](https://github.com/wishnuat/headroom/actions/workflows/ci.yml/badge.svg)](https://github.com/wishnuat/headroom/actions/workflows/ci.yml)

**"I need 80 GB for a game." Headroom finds it, starting with the safest space, and never removes your files
without asking twice.**

![Headroom tutorial: set a goal, scan, review the plan, two confirmations, report](docs/headroom-demo.gif)

[Watch the tutorial in full quality (MP4)](docs/headroom-demo.mp4). It was recorded headlessly from the real UI
with a mocked backend and fictional data; see `demo-video/`.

When a disk fills up, people buy a bigger SSD or delete things at random. Space analyzers (WizTree, TreeSize) show
*where* the space went, and cleaners (Storage Sense, CCleaner) clear temp files. Neither knows that a Docker disk
never shrinks, that a search index quietly grew to 20 GB, or which of 4,000 downloads you opened once and forgot.
Headroom grew out of a real cleanup session on a 512 GB laptop that went from **35.9 GB to 152.7 GB free** without
a new drive. Every detector here is something that worked in that session, and every safety rule is something that
almost went wrong.

## How it works for you

1. **Set a goal**: "I want 80 GB free" (or just scan)
2. **Get a plan**: findings are grouped by risk and pre-selected **safest first** until the goal is reached. A bar
   shows used space, the space you'll get back, and where the goal sits. If even everything Headroom found can't
   reach the goal, it says so
3. **Review**: expand any finding to see every file, open its folder, and untick what you want to keep
4. **Confirm**: removing *your* files takes **two confirmations**. First "Are you sure? These files will be
   permanently deleted", then a choice between **Recycle Bin** (restorable, but the space stays in use until it's
   emptied, and the dialog says how much) and **Delete permanently**
5. **Report**: before/after free space, per-step results, files skipped because they were in use, and a CSV log of
   every path touched

## What it finds

| Tier | Finding | Notes |
|---|---|---|
| **Safe** | Temp files | Anything touched in the last 24 h is kept (likely in use) |
| | Browser caches | Chrome, Edge and Brave (Cache, Code Cache, GPU cache, service-worker cache). You stay signed in |
| | Package-manager caches | npm, pip, Yarn, Gradle |
| | Crash dumps, shader caches, Recycle Bin | |
| | **Compress data folders** | Folders with ≥ 100 MB of CSV/JSON/text get NTFS compression. Files stay in place and open normally. The real-world saving was 15.3 GB → 3.7 GB |
| **Admin** | Windows Update downloads, Windows Temp, component store (DISM) | |
| | **Oversized Windows Search index** | Detects a `Windows.db` over 4 GB, rebuilds it, and keeps Downloads out of content indexing so it doesn't grow back |
| | **Docker disk compaction** | `docker_data.vhdx` never shrinks on its own. Compacted with diskpart; containers and images are kept |
| | Visual Studio installer cache | |
| | Turn off hibernation | Never selected automatically |
| **Review** | **Old downloads you never edited** | Older than 90 days (configurable) *and* never saved after downloading |
| | Duplicate downloads, archives already extracted, old installers | One copy of each duplicate is kept |
| | Android emulators | Never selected automatically |
| **Info** | Downloads you edited (protected), WSL distros, several Visual Studio installs, large page file, Windows.old | Shown with advice, never touched |

## Safety design

- **The guard runs in the executor, not the UI.** Every path is checked right before it's touched. It must be
  under your user folders, never in Windows, Program Files or ProgramData, never another user's folder, never a
  top-level folder such as Documents or AppData, never contain `..`, and never fall under a folder you marked
  *never touch*. Tests feed the executor forged findings that point at system files and check that nothing is
  touched
- **The UI can't name files.** It sends finding IDs and the paths you unticked. Paths come from the backend's own
  scan results
- **"Never edited" is about the file, "old" is about its arrival.** A game repack extracted *yesterday* keeps its
  2019 timestamps, but the folder it was extracted into is new, so the file isn't old. An edited file stays
  protected even when it's moved into a new folder. Both cases are real bugs that the first scan on a real machine
  caught, and both are now regression tests
- **One administrator prompt.** All admin tasks are written into one PowerShell script with a try/catch per task.
  It runs elevated once and reports per-task JSON. The only dynamic value (a Docker `.vhdx` path) is validated
  against an allow-list
- **Recycle Bin** uses the shell (`SHFileOperationW` + `FOF_ALLOWUNDO`), so restores work from Explorer as usual

## Architecture

```
React UI ── scan / plan / run (ids only) ──▶ Rust
                                             detect   six detectors over an Env (all paths), in parallel
                                             planner  pure: tiers Safe → Admin → Review, biggest first, estimates at 80 %
                                             exec     delete-contents · user files (recycle | permanent) · compact.exe · empty bin
                                             guard    deny/allow rules, checked for every path
                                             admin    one elevated script, JSON results
```

Detectors take an `Env` (profile, AppData, Downloads, ProgramData, Windows…) instead of reading system locations
directly, so the tests run them against a generated fake profile.

## Development

```bash
npm install
npm run tauri dev
npm run tauri build                         # installer → src-tauri/target/release/bundle/nsis/

cd src-tauri
cargo test                                  # unit + detectors on a fake profile + executor (real deletes/compression in temp)
cargo run --release --example scan -- 80    # read-only scan of this PC, plus the plan for an 80 GB goal
```

`preview/` serves the real UI with the Tauri APIs mocked (fictional data), for screenshots and the demo video.

## Roadmap

- [ ] Other drives (D:, external) as scan targets
- [ ] Move big folders to another drive with a junction ("make room by moving")
- [ ] Scheduled checks with a tray notification when free space drops below a threshold
- [ ] Code signing

## License

MIT
