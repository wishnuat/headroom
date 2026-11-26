// Browser-only stand-in for @tauri-apps/api/core: fictional data for UI review, screenshots and the demo video.
const GB = 1024 ** 3, MB = 1024 ** 2;
const U = "C:\\Users\\alex";
const now = Date.now();
const it = (path: string, bytes: number, note: string | null = null) => ({ path, bytes, modified: now - 200 * 864e5, note });

const DISK = { drive: "C:", free: 36 * GB, total: 475 * GB };

export const FINDINGS = [
  { id: "dl-old", category: "downloads", title: "Old downloads you never edited", detail: "Downloaded more than 90 days ago and never saved again: things you opened once to look at. Files you edited are protected.", risk: "review", bytes: 21.4 * GB, estimated: false, auto: true, action: { kind: "removeUserFiles" },
    items: [it(`${U}\\Downloads\\Season2_4K_master.mkv`, 8.2 * GB), it(`${U}\\Downloads\\dataset_2024_full.zip`, 5.1 * GB), it(`${U}\\Downloads\\Trip_footage_raw.mp4`, 3.9 * GB), it(`${U}\\Downloads\\Q3 sales export.csv`, 1.4 * GB), it(`${U}\\Downloads\\webinar-recording.mp4`, 1.1 * GB), it(`${U}\\Downloads\\Monthly report March.xlsx`, 0.4 * GB), it(`${U}\\Downloads\\brochure_final_v3.pdf`, 0.12 * GB)] },
  { id: "compress", category: "compression", title: "Compress data folders", detail: "Big folders of CSV, JSON and text. Windows NTFS compression typically shrinks these 3–4×. Every file stays exactly where it is and opens as usual.", risk: "safe", bytes: 10.7 * GB, estimated: true, auto: true, action: { kind: "compress" },
    items: [it(`${U}\\Documents\\Reports\\Daily exports`, 8.1 * GB, "11.6 GB of CSV/JSON/text"), it(`${U}\\Documents\\Logs\\GPS raw`, 2.6 * GB, "3.7 GB of CSV/JSON/text")] },
  { id: "browser-cache", category: "caches", title: "Browser caches", detail: "Cached web pages and scripts from Chrome, Edge and Brave. Sites load them again when needed, and you stay signed in.", risk: "safe", bytes: 3.8 * GB, estimated: false, auto: true, action: { kind: "deleteContents", minAgeHours: 0 },
    items: [it(`${U}\\AppData\\Local\\Google\\Chrome\\User Data\\Default\\Cache`, 2.9 * GB), it(`${U}\\AppData\\Local\\Microsoft\\Edge\\User Data\\Default\\Cache`, 0.9 * GB)] },
  { id: "temp", category: "caches", title: "Temporary files", detail: "Files apps left in your Temp folder. Anything touched in the last 24 hours is kept, in case it's still in use.", risk: "safe", bytes: 2.3 * GB, estimated: false, auto: true, action: { kind: "deleteContents", minAgeHours: 24 }, items: [it(`${U}\\AppData\\Local\\Temp`, 2.3 * GB)] },
  { id: "dev-cache", category: "developer", title: "Package manager caches", detail: "npm, pip, Yarn and Gradle download caches. Packages are downloaded again the next time a build needs them.", risk: "safe", bytes: 6.4 * GB, estimated: false, auto: true, action: { kind: "deleteContents", minAgeHours: 0 }, items: [it(`${U}\\.gradle\\caches`, 5.7 * GB), it(`${U}\\AppData\\Local\\npm-cache`, 0.7 * GB)] },
  { id: "recycle-bin", category: "caches", title: "Recycle Bin", detail: "Files you already deleted. They still use space on the drive until the Recycle Bin is emptied.", risk: "safe", bytes: 1.2 * GB, estimated: false, auto: true, action: { kind: "emptyRecycleBin" }, items: [] },
  { id: "docker-vhdx", category: "developer", title: "Compact Docker's virtual disk", detail: "Docker's disk file grows but never shrinks on its own. Compacting it returns the unused space. Docker and WSL are stopped for a minute while it runs. Your containers and images are kept.", risk: "admin", bytes: 3.2 * GB, estimated: true, auto: true, action: { kind: "admin", task: { task: "compactVhdx" } }, items: [it(`${U}\\AppData\\Local\\Docker\\wsl\\disk\\docker_data.vhdx`, 21.3 * GB)] },
  { id: "win-update", category: "system", title: "Windows Update downloads", detail: "Update files that were already installed. Windows downloads anything it still needs.", risk: "admin", bytes: 2.3 * GB, estimated: false, auto: true, action: { kind: "admin", task: { task: "windowsUpdateCache" } }, items: [it("C:\\Windows\\SoftwareDistribution\\Download", 2.3 * GB)] },
  { id: "search-index", category: "searchIndex", title: "Oversized Windows Search index", detail: "The search index has grown far beyond its usual 1–3 GB, typically from indexing the contents of thousands of CSV/JSON files. Rebuilding it starts it fresh, and your Downloads folder is excluded from content indexing so it doesn't grow back.", risk: "admin", bytes: 19 * GB, estimated: true, auto: true, action: { kind: "admin", task: { task: "rebuildSearchIndex" } }, items: [it("C:\\ProgramData\\Microsoft\\Search\\Data\\Applications\\Windows\\Windows.db", 20 * GB)] },
  { id: "hibernation", category: "system", title: "Turn off hibernation", detail: "Frees the hibernation file (about the size of your RAM). This also disables Hibernate and Fast Startup. Sleep keeps working. Never selected automatically.", risk: "admin", bytes: 12.6 * GB, estimated: false, auto: false, action: { kind: "admin", task: { task: "disableHibernation" } }, items: [it("C:\\hiberfil.sys", 12.6 * GB)] },
  { id: "dl-installers", category: "downloads", title: "Old installers", detail: "Setup files older than 30 days. The apps stay installed, and installers can be downloaded again.", risk: "review", bytes: 0.6 * GB, estimated: false, auto: true, action: { kind: "removeUserFiles" }, items: [it(`${U}\\Downloads\\VSCodeUserSetup-x64.exe`, 0.1 * GB), it(`${U}\\Downloads\\Python-3.13-amd64.exe`, 0.03 * GB)] },
  { id: "android-avd", category: "developer", title: "Android emulators", detail: "Virtual devices from Android Studio. Delete the ones you don't use; they can be recreated any time.", risk: "review", bytes: 9.2 * GB, estimated: false, auto: false, action: { kind: "removeUserFiles" }, items: [it(`${U}\\.android\\avd\\Medium_Phone.avd`, 9.2 * GB, "Android emulator. Can be recreated in Android Studio")] },
  { id: "wsl", category: "developer", title: "WSL Linux distros (not touched)", detail: "Your Linux environments under WSL. Headroom never removes these. To reclaim space, clean up inside the distro, then compact its disk.", risk: "info", bytes: 20.2 * GB, estimated: false, auto: false, action: { kind: "none" }, items: [it(`${U}\\AppData\\Local\\wsl\\{e326}\\ext4.vhdx`, 20.2 * GB)] },
  { id: "dl-edited", category: "downloads", title: "Old downloads you edited (protected)", detail: "These were changed after downloading, so Headroom leaves them alone.", risk: "info", bytes: 1.8 * GB, estimated: false, auto: false, action: { kind: "none" }, items: [it(`${U}\\Downloads\\Budget 2026 (my edits).xlsx`, 0.02 * GB)] },
].sort((a, b) => b.bytes - a.bytes);

export class Channel<T> {
  onmessage: (m: T) => void = () => {};
}

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
const tier = (r: string) => ({ safe: 0, admin: 1, review: 2, info: 9 } as Record<string, number>)[r];

export async function invoke(cmd: string, args?: any): Promise<any> {
  switch (cmd) {
    case "get_disk": return { ...DISK };
    case "get_settings": return { downloadsDays: 90, neverTouch: [`${U}\\Documents\\PRIVATE`] };
    case "save_settings": return;
    case "scan": {
      for (const label of ["Search index", "Windows", "Developer tools", "Caches", "Downloads", "Data folders"]) {
        await sleep(260);
        args.onEvent.onmessage({ type: "progress", label });
      }
      await sleep(200);
      args.onEvent.onmessage({ type: "done", findings: structuredClone(FINDINGS), millis: 17842 });
      return;
    }
    case "plan": {
      const c = FINDINGS.filter((f) => f.risk !== "info" && f.auto).sort((a, b) => tier(a.risk) - tier(b.risk) || b.bytes - a.bytes);
      if (args.need == null) return c.filter((f) => f.risk === "safe").map((f) => f.id);
      let got = 0; const out: string[] = [];
      for (const f of c) { if (got >= args.need) break; got += f.estimated ? f.bytes * 0.8 : f.bytes; out.push(f.id); }
      return out;
    }
    case "run": {
      const ch = args.onEvent;
      let freed = 0;
      const results = [];
      for (const s of args.selection) {
        const f = FINDINGS.find((x) => x.id === s.id)!;
        if (f.risk === "admin") continue;
        ch.onmessage({ type: "step", id: f.id, title: f.title });
        await sleep(500);
        const recycled = f.risk === "review" && args.mode === "recycleBin" ? f.bytes : 0;
        const fr = recycled ? 0 : Math.round(f.estimated ? f.bytes * 0.9 : f.bytes);
        freed += fr;
        const r = { id: f.id, title: f.title, freed: fr, recycled, done: Math.max(1, f.items.length), skipped: f.id === "temp" ? 14 : 0, errors: [] };
        results.push(r);
        ch.onmessage({ type: "stepDone", result: r });
      }
      const admins = args.selection.map((s: any) => FINDINGS.find((x) => x.id === s.id)!).filter((f: any) => f.risk === "admin");
      if (admins.length) {
        ch.onmessage({ type: "adminPrompt" });
        for (const f of admins) ch.onmessage({ type: "step", id: f.id, title: f.title });
        await sleep(1200);
        for (const f of admins) {
          const fr = Math.round(f.estimated ? f.bytes * 0.95 : f.bytes);
          freed += fr;
          const r = { id: f.id, title: f.title, freed: fr, recycled: 0, done: 1, skipped: 0, errors: [] };
          results.push(r);
          ch.onmessage({ type: "stepDone", result: r });
        }
      }
      DISK.free += freed;
      ch.onmessage({ type: "done", beforeFree: 36 * GB, afterFree: DISK.free, log: "C:\\Users\\alex\\AppData\\Roaming\\id.wishnu.headroom\\logs\\headroom.csv", results });
      return;
    }
    default: return;
  }
}
void MB;
