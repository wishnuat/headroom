export type Risk = "safe" | "admin" | "review" | "info";
export type Category = "caches" | "downloads" | "compression" | "searchIndex" | "developer" | "system";

export interface Item {
  path: string;
  bytes: number;
  modified: number | null;
  note: string | null;
}

export type Action =
  | { kind: "deleteContents"; minAgeHours: number }
  | { kind: "removeUserFiles" }
  | { kind: "compress" }
  | { kind: "emptyRecycleBin" }
  | { kind: "admin"; task: { task: string } }
  | { kind: "none" };

export interface Finding {
  id: string;
  category: Category;
  title: string;
  detail: string;
  risk: Risk;
  bytes: number;
  estimated: boolean;
  items: Item[];
  action: Action;
  auto: boolean;
}

export interface Disk {
  drive: string;
  free: number;
  total: number;
}

export interface Settings {
  downloadsDays: number;
  neverTouch: string[];
}

export type ScanEvent =
  | { type: "progress"; label: string }
  | { type: "done"; findings: Finding[]; millis: number };

export interface StepResult {
  id: string;
  title: string;
  freed: number;
  recycled: number;
  done: number;
  skipped: number;
  errors: string[];
}

export type RunEvent =
  | { type: "step"; id: string; title: string }
  | { type: "stepDone"; result: StepResult }
  | { type: "adminPrompt" }
  | { type: "done"; beforeFree: number; afterFree: number; log: string; results: StepResult[] };

export const DETECTORS = ["Caches", "Downloads", "Data folders", "Search index", "Developer tools", "Windows"];

export const TIERS: { risk: Risk; title: string; blurb: string }[] = [
  { risk: "safe", title: "Safe to clean", blurb: "Caches and temporary data that apps rebuild by themselves, plus compression that keeps every file." },
  { risk: "admin", title: "System cleanup", blurb: "Windows and developer-tool data. Windows asks for administrator permission once for all of these." },
  { risk: "review", title: "Your files: please review", blurb: "Things you downloaded or created. Untick anything you want to keep. You'll be asked twice before anything is removed." },
  { risk: "info", title: "Good to know", blurb: "Big items Headroom won't touch, with advice on what you can do yourself." },
];

const GBn = 1024 ** 3;
export const fmtBytes = (b: number) => {
  const gb = b / GBn;
  if (gb >= 100) return `${gb.toFixed(0)} GB`;
  if (gb >= 0.95) return `${gb.toFixed(1)} GB`;
  const mb = b / 1024 ** 2;
  return mb >= 1 ? `${mb.toFixed(0)} MB` : `${Math.max(1, Math.round(b / 1024))} KB`;
};
export const GB = GBn;
/** Estimates count at 80 %, like the planner. */
export const expected = (f: Finding, bytes = f.bytes) => (f.estimated ? Math.floor(bytes * 0.8) : bytes);
