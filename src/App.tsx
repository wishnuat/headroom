import { useEffect, useMemo, useState } from "react";
import { Channel, invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { DETECTORS, Disk, expected, Finding, fmtBytes, GB, RunEvent, ScanEvent, Settings, StepResult, TIERS } from "./types";
import "./App.css";

type Phase = "start" | "scanning" | "results" | "running" | "report";
type Dialog = null | "confirmSimple" | "confirm1" | "confirm2";
interface Report { beforeFree: number; afterFree: number; log: string; results: StepResult[] }

const PRESETS = [10, 25, 50, 100];

export default function App() {
  const [disk, setDisk] = useState<Disk | null>(null);
  const [goalGb, setGoalGb] = useState<string>("");
  const [phase, setPhase] = useState<Phase>("start");
  const [done, setDone] = useState<string[]>([]);
  const [findings, setFindings] = useState<Finding[]>([]);
  const [scanMs, setScanMs] = useState(0);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [excluded, setExcluded] = useState<Record<string, Set<string>>>({});
  const [openIds, setOpenIds] = useState<Set<string>>(new Set());
  const [dialog, setDialog] = useState<Dialog>(null);
  const [steps, setSteps] = useState<{ id: string; title: string; result?: StepResult }[]>([]);
  const [adminAsked, setAdminAsked] = useState(false);
  const [report, setReport] = useState<Report | null>(null);
  const [error, setError] = useState("");
  const [showSettings, setShowSettings] = useState(false);

  const refreshDisk = () => invoke<Disk>("get_disk").then(setDisk);
  useEffect(() => { refreshDisk(); }, []);

  const goal = Number(goalGb) > 0 ? Number(goalGb) * GB : null;
  /** Space still missing to reach "goal free". */
  const need = goal && disk ? Math.max(0, goal - disk.free) : null;

  const startScan = async () => {
    setPhase("scanning"); setDone([]); setError(""); setReport(null); setExcluded({}); setOpenIds(new Set());
    const ch = new Channel<ScanEvent>();
    ch.onmessage = async (e) => {
      if (e.type === "progress") setDone((d) => [...d, e.label]);
      else {
        setFindings(e.findings);
        setScanMs(e.millis);
        const ids = await invoke<string[]>("plan", { need: need === null ? null : Math.max(need, 1) });
        setSelected(new Set(ids));
        refreshDisk();
        setPhase("results");
      }
    };
    try { await invoke("scan", { onEvent: ch }); } catch (err) { setError(String(err)); setPhase("start"); }
  };

  // selection maths
  const sizeOf = (f: Finding) => {
    const ex = excluded[f.id];
    if (!ex || !ex.size || f.risk === "admin") return f.bytes;
    return f.items.filter((i) => !ex.has(i.path)).reduce((n, i) => n + i.bytes, 0);
  };
  const chosen = findings.filter((f) => selected.has(f.id));
  const planned = chosen.reduce((n, f) => n + expected(f, sizeOf(f)), 0);
  const reviewChosen = chosen.filter((f) => f.risk === "review");
  const reviewBytes = reviewChosen.reduce((n, f) => n + sizeOf(f), 0);
  const reviewFiles = reviewChosen.reduce((n, f) => n + f.items.length - (excluded[f.id]?.size ?? 0), 0);
  const adminChosen = chosen.some((f) => f.risk === "admin");
  const maxPossible = useMemo(() => findings.filter((f) => f.risk !== "info").reduce((n, f) => n + expected(f), 0), [findings]);

  const toggle = (id: string) => setSelected((s) => { const n = new Set(s); n.has(id) ? n.delete(id) : n.add(id); return n; });
  const toggleItem = (fid: string, path: string) => setExcluded((ex) => {
    const n = new Set(ex[fid] ?? []); n.has(path) ? n.delete(path) : n.add(path);
    return { ...ex, [fid]: n };
  });
  const toggleOpen = (id: string) => setOpenIds((s) => { const n = new Set(s); n.has(id) ? n.delete(id) : n.add(id); return n; });

  const askToRun = () => setDialog(reviewChosen.length ? "confirm1" : "confirmSimple");

  const runCleanup = async (mode: "recycleBin" | "permanent") => {
    setDialog(null);
    setPhase("running");
    setSteps([]); setAdminAsked(false);
    const ch = new Channel<RunEvent>();
    ch.onmessage = (e) => {
      if (e.type === "step") setSteps((s) => s.some((x) => x.id === e.id) ? s : [...s, { id: e.id, title: e.title }]);
      else if (e.type === "stepDone") setSteps((s) => s.map((x) => (x.id === e.result.id ? { ...x, result: e.result } : x)));
      else if (e.type === "adminPrompt") setAdminAsked(true);
      else { setReport(e); refreshDisk(); setPhase("report"); }
    };
    const selection = chosen.map((f) => ({ id: f.id, excluded: [...(excluded[f.id] ?? [])] }));
    try { await invoke("run", { selection, mode, onEvent: ch }); } catch (err) { setError(String(err)); setPhase("results"); }
  };

  const usedPct = disk ? ((disk.total - disk.free) / disk.total) * 100 : 0;

  return (
    <div className="app">
      <header className="top">
        <div className="brand"><span className="logo" />Headroom</div>
        {disk && (
          <div className="disk" title={`${fmtBytes(disk.free)} free of ${fmtBytes(disk.total)}`}>
            <span className="drive">{disk.drive}</span>
            <div className="diskbar"><div style={{ width: `${usedPct}%` }} className={usedPct > 90 ? "hot" : ""} /></div>
            <span><b>{fmtBytes(disk.free)}</b> free of {fmtBytes(disk.total)}</span>
          </div>
        )}
        <button className="ghost" onClick={() => setShowSettings(true)}>Settings</button>
      </header>

      {error && <div className="banner err">{error}</div>}

      {phase === "start" && (
        <main className="hero">
          <h1>Make room without buying a bigger drive</h1>
          <p className="lead">Tell Headroom how much free space you need. It finds it, starting with the safest space, and never removes your files without asking twice.</p>
          <div className="goalrow">
            <label>I want</label>
            <input type="number" min={1} placeholder="e.g. 110" value={goalGb} onChange={(e) => setGoalGb(e.target.value)} onKeyDown={(e) => e.key === "Enter" && startScan()} />
            <label>GB free</label>
            <button className="primary" onClick={startScan}>{goalGb ? "Find the space" : "Just scan"}</button>
          </div>
          <div className="presets">
            {PRESETS.map((p) => <button key={p} className={`chip ${Number(goalGb) === p ? "on" : ""}`} onClick={() => setGoalGb(String(p))}>{p} GB</button>)}
          </div>
          {disk && goal !== null && (
            <p className="hint">{goal <= disk.free ? `You already have ${fmtBytes(disk.free)} free, so the goal is met. Scan anyway to tidy up.` : `That's ${fmtBytes(goal - disk.free)} more than you have now.`}</p>
          )}
          <ul className="promises">
            <li><b>Caches first.</b> Data that apps rebuild on their own.</li>
            <li><b>Your files last</b>, and only after two confirmations.</li>
            <li><b>Edited files are protected.</b> So are folders you mark "never touch".</li>
          </ul>
        </main>
      )}

      {phase === "scanning" && (
        <main className="center">
          <div className="spinner" />
          <h2>Looking for space…</h2>
          <ul className="checks">
            {DETECTORS.map((d) => <li key={d} className={done.includes(d) ? "ok" : ""}>{done.includes(d) ? "✓" : "·"} {d}</li>)}
          </ul>
        </main>
      )}

      {phase === "results" && disk && (
        <>
          <section className="goalbar">
            <GoalBar disk={disk} planned={planned} goal={goal} />
            <div className="goaltext">
              {goal === null ? (
                <span>Selected: <b>{fmtBytes(planned)}</b>. You'd have <b>{fmtBytes(disk.free + planned)}</b> free.</span>
              ) : disk.free + planned >= goal ? (
                <span className="good">✓ This plan reaches your goal: <b>{fmtBytes(disk.free + planned)}</b> free (goal {fmtBytes(goal)}).</span>
              ) : disk.free + maxPossible >= goal ? (
                <span>Selected: <b>{fmtBytes(planned)}</b>. Tick more to reach {fmtBytes(goal)}.</span>
              ) : (
                <span className="warn">Even everything Headroom found ({fmtBytes(maxPossible)}) won't reach {fmtBytes(goal)} free. Consider moving big folders to another drive or the cloud.</span>
              )}
              <span className="muted"> · scanned in {(scanMs / 1000).toFixed(1)} s</span>
            </div>
          </section>

          <main className="results">
            {TIERS.map((t) => {
              const list = findings.filter((f) => f.risk === t.risk);
              if (!list.length) return null;
              return (
                <section key={t.risk} className={`tier tier-${t.risk}`}>
                  <h3>{t.title}</h3>
                  <p className="muted">{t.blurb}</p>
                  {list.map((f) => (
                    <FindingCard key={f.id} f={f} checked={selected.has(f.id)} onToggle={() => toggle(f.id)}
                      size={sizeOf(f)} open={openIds.has(f.id)} onOpen={() => toggleOpen(f.id)}
                      excluded={excluded[f.id] ?? new Set()} onItem={(p) => toggleItem(f.id, p)} />
                  ))}
                </section>
              );
            })}
            {findings.length === 0 && <div className="center"><h2>Nothing worth cleaning</h2><p className="muted">Your drive is already tidy.</p></div>}
          </main>

          <footer className="actionbar">
            <span>{chosen.length} selected · <b>{fmtBytes(planned)}</b>{chosen.some((f) => f.estimated) ? " (estimated)" : ""}</span>
            {adminChosen && <span className="muted">🛡 includes steps that need administrator permission</span>}
            <div className="spacer" />
            <button className="ghost" onClick={() => setPhase("start")}>Back</button>
            <button className="primary" disabled={!chosen.length} onClick={askToRun}>Clean {fmtBytes(planned)}</button>
          </footer>
        </>
      )}

      {phase === "running" && (
        <main className="center">
          <div className="spinner" />
          <h2>Cleaning…</h2>
          {adminAsked && <p className="muted">If Windows asks for administrator permission, choose <b>Yes</b> to run the system steps.</p>}
          <ul className="steps">
            {steps.map((s) => (
              <li key={s.id} className={s.result ? (s.result.errors.length ? "bad" : "ok") : "busy"}>
                <span>{s.result ? (s.result.errors.length ? "!" : "✓") : "…"}</span>
                {s.title}
                {s.result && <b>{fmtBytes(s.result.freed + s.result.recycled)}</b>}
              </li>
            ))}
          </ul>
        </main>
      )}

      {phase === "report" && report && <ReportView r={report} goal={goal} onAgain={() => { setPhase("start"); }} />}

      {dialog === "confirmSimple" && (
        <Modal title={`Clean ${fmtBytes(planned)}?`} onClose={() => setDialog(null)}>
          <p>Caches and temporary data are rebuilt by apps when they need them. Compressed folders keep every file.</p>
          {adminAsked || adminChosen ? <p className="muted">Windows will ask for administrator permission once for the system steps.</p> : null}
          <div className="modalbtns">
            <button className="ghost" onClick={() => setDialog(null)}>Cancel</button>
            <button className="primary" onClick={() => runCleanup("permanent")}>Clean now</button>
          </div>
        </Modal>
      )}
      {dialog === "confirm1" && (
        <Modal title="Are you sure?" onClose={() => setDialog(null)} danger>
          <p><b>{reviewFiles.toLocaleString()} of your files ({fmtBytes(reviewBytes)})</b> will be permanently deleted.</p>
          <p className="muted">They come from: {reviewChosen.map((f) => f.title).join(", ")}. Files you edited after downloading are not included.</p>
          <div className="modalbtns">
            <button className="ghost" onClick={() => setDialog(null)}>Cancel</button>
            <button className="danger" onClick={() => setDialog("confirm2")}>Yes, continue</button>
          </div>
        </Modal>
      )}
      {dialog === "confirm2" && (
        <Modal title="Delete permanently, or move to the Recycle Bin?" onClose={() => setDialog(null)} danger>
          <div className="choices">
            <button className="choice" onClick={() => runCleanup("recycleBin")}>
              <b>Move to Recycle Bin</b>
              <span>You can restore them from the Recycle Bin. But the Recycle Bin is on the same drive, so <b>{fmtBytes(reviewBytes)} stays in use</b> until you empty it.</span>
            </button>
            <button className="choice destroy" onClick={() => runCleanup("permanent")}>
              <b>Delete permanently</b>
              <span>Frees <b>{fmtBytes(reviewBytes)}</b> right away. This can't be undone. A log of every file is saved.</span>
            </button>
          </div>
          <div className="modalbtns"><button className="ghost" onClick={() => setDialog(null)}>Cancel</button></div>
        </Modal>
      )}

      {showSettings && <SettingsPanel onClose={() => setShowSettings(false)} />}
    </div>
  );
}

function GoalBar({ disk, planned, goal }: { disk: Disk; planned: number; goal: number | null }) {
  const pct = (b: number) => Math.min(100, (b / disk.total) * 100);
  return (
    <div className="gbar">
      <div className="used" style={{ width: `${100 - pct(disk.free)}%` }} />
      <div className="gain" style={{ left: `${100 - pct(disk.free)}%`, width: `${pct(Math.min(planned, disk.total - disk.free))}%` }} />
      {goal !== null && <div className="goalmark" style={{ left: `${100 - pct(goal)}%` }} title={`Goal: ${fmtBytes(goal)} free`}><span>goal</span></div>}
    </div>
  );
}

function FindingCard({ f, checked, onToggle, size, open, onOpen, excluded, onItem }: {
  f: Finding; checked: boolean; onToggle: () => void; size: number; open: boolean; onOpen: () => void; excluded: Set<string>; onItem: (p: string) => void;
}) {
  const actionable = f.risk !== "info";
  const perItem = f.risk === "review" || f.action.kind === "compress";
  const shown = f.items.slice(0, 300);
  return (
    <article className={`card ${checked ? "on" : ""}`}>
      <div className="cardhead">
        {actionable ? <input type="checkbox" checked={checked} onChange={onToggle} aria-label={`Select ${f.title}`} /> : <span className="infodot">i</span>}
        <div className="cardtitle" onClick={actionable ? onToggle : onOpen}>
          <b>{f.title}</b>
          {!f.auto && actionable && <span className="tag">manual</span>}
          <p>{f.detail}</p>
        </div>
        <div className="cardsize">{f.estimated ? "~" : ""}{fmtBytes(size)}{f.action.kind === "compress" && <small>saved</small>}</div>
      </div>
      {f.items.length > 0 && (
        <button className="link" onClick={onOpen}>{open ? "Hide" : "Show"} {f.items.length.toLocaleString()} {f.items.length === 1 ? "item" : "items"}{perItem && excluded.size ? ` · ${excluded.size} kept` : ""}</button>
      )}
      {open && (
        <ul className="items">
          {shown.map((i) => (
            <li key={i.path} className={excluded.has(i.path) ? "kept" : ""}>
              {perItem && <input type="checkbox" checked={!excluded.has(i.path)} onChange={() => onItem(i.path)} aria-label="Include" />}
              <span className="ipath" title={i.path}>{i.path}</span>
              {i.note && <span className="inote">{i.note}</span>}
              <span className="isize">{fmtBytes(i.bytes)}</span>
              <button className="link" onClick={() => invoke("reveal_path", { path: i.path })}>Show</button>
            </li>
          ))}
          {f.items.length > shown.length && <li className="muted">…and {f.items.length - shown.length} smaller items</li>}
        </ul>
      )}
    </article>
  );
}

function ReportView({ r, goal, onAgain }: { r: Report; goal: number | null; onAgain: () => void }) {
  const freed = Math.max(0, r.afterFree - r.beforeFree);
  const recycled = r.results.reduce((n, x) => n + x.recycled, 0);
  const problems = r.results.filter((x) => x.errors.length);
  const skipped = r.results.reduce((n, x) => n + x.skipped, 0);
  return (
    <main className="report">
      <div className="big">
        <div><span className="muted">Before</span><b>{fmtBytes(r.beforeFree)}</b></div>
        <div className="arrow">→</div>
        <div><span className="muted">Now free</span><b className="good">{fmtBytes(r.afterFree)}</b></div>
      </div>
      <p className="lead">{freed > 0 ? `Headroom gave you ${fmtBytes(freed)} back.` : "Done."} {goal !== null && (r.afterFree >= goal ? "Your goal is met 🎉" : `Goal: ${fmtBytes(goal)} free.`)}</p>
      {recycled > 0 && (
        <div className="banner">
          {fmtBytes(recycled)} went to the Recycle Bin. That space is freed once you empty it.{" "}
          <button className="link" onClick={() => invoke("open_recycle_bin")}>Open Recycle Bin</button>
        </div>
      )}
      <ul className="steps final">
        {r.results.map((x) => (
          <li key={x.id} className={x.errors.length ? "bad" : "ok"}>
            <span>{x.errors.length ? "!" : "✓"}</span>{x.title}
            <b>{fmtBytes(x.freed + x.recycled)}</b>
            {x.errors.length > 0 && <em>{x.errors[0]}</em>}
          </li>
        ))}
      </ul>
      {(skipped > 0 || problems.length > 0) && <p className="muted">{skipped > 0 && `${skipped.toLocaleString()} files were in use or protected and were skipped. `}Details are in the log.</p>}
      <div className="modalbtns">
        <button className="ghost" onClick={() => invoke("open_path", { path: r.log })}>Open log</button>
        <button className="primary" onClick={onAgain}>Done</button>
      </div>
    </main>
  );
}

function Modal({ title, children, onClose, danger }: { title: string; children: React.ReactNode; onClose: () => void; danger?: boolean }) {
  useEffect(() => {
    const k = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", k);
    return () => window.removeEventListener("keydown", k);
  }, [onClose]);
  return (
    <div className="overlay" onClick={onClose}>
      <div className={`modal ${danger ? "danger" : ""}`} onClick={(e) => e.stopPropagation()} role="dialog" aria-modal>
        <h2>{title}</h2>
        {children}
      </div>
    </div>
  );
}

function SettingsPanel({ onClose }: { onClose: () => void }) {
  const [s, setS] = useState<Settings | null>(null);
  useEffect(() => { invoke<Settings>("get_settings").then(setS); }, []);
  if (!s) return null;
  const save = (n: Settings) => { setS(n); invoke("save_settings", { settings: n }); };
  const add = async () => {
    const dir = await open({ directory: true, title: "Folder Headroom must never touch" });
    if (typeof dir === "string" && !s.neverTouch.includes(dir)) save({ ...s, neverTouch: [...s.neverTouch, dir] });
  };
  return (
    <Modal title="Settings" onClose={onClose}>
      <label className="field">
        <span>Downloads count as "old" after</span>
        <input type="number" min={7} value={s.downloadsDays} onChange={(e) => save({ ...s, downloadsDays: Math.max(7, Number(e.target.value) || 90) })} /> days
      </label>
      <div className="field col">
        <span>Never touch these folders</span>
        <ul className="never">
          {s.neverTouch.map((p) => (
            <li key={p}><span title={p}>{p}</span><button className="link" onClick={() => save({ ...s, neverTouch: s.neverTouch.filter((x) => x !== p) })}>Remove</button></li>
          ))}
          {!s.neverTouch.length && <li className="muted">None yet. Windows, Program Files and other users' folders are always protected.</li>}
        </ul>
        <button className="ghost" onClick={add}>Add folder…</button>
      </div>
      <p className="muted">Changes apply to the next scan.</p>
      <div className="modalbtns"><button className="primary" onClick={onClose}>Done</button></div>
    </Modal>
  );
}
