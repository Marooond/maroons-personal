// Pure helpers for Right Now and Memory. Unit-tested in model.test.ts.
import type { AppGroup } from "./types";

export type AppSort = "name" | "cpu" | "memory" | "io" | "gpu";

const ioOf = (g: AppGroup) => (g.ioReadBps ?? 0) + (g.ioWriteBps ?? 0);

export function sortApps(apps: AppGroup[], key: AppSort, desc: boolean): AppGroup[] {
  const val = (g: AppGroup): number | string =>
    key === "name" ? g.name.toLowerCase() : key === "cpu" ? (g.cpu ?? -1) : key === "memory" ? g.privateWs : key === "io" ? ioOf(g) : (g.gpu ?? -1);
  return [...apps].sort((a, b) => {
    const x = val(a);
    const y = val(b);
    const c = typeof x === "string" ? x.localeCompare(y as string) : x - (y as number);
    return (desc ? -c : c) || a.name.localeCompare(b.name);
  });
}

/** Not real apps: never shown as a hotspot. */
const NOT_APPS = new Set(["win:memory compression", "win:registry", "win:system", "win:secure system"]);

function top(apps: AppGroup[], metric: (g: AppGroup) => number | null, min: number): AppGroup | null {
  let best: AppGroup | null = null;
  let bv = min;
  for (const g of apps) {
    if (NOT_APPS.has(g.id)) continue;
    const v = metric(g);
    if (v !== null && v > bv) {
      best = g;
      bv = v;
    }
  }
  return best;
}

/** The busiest app per resource (null when nothing registers). */
export function hotspots(apps: AppGroup[]) {
  return {
    cpu: top(apps, (g) => g.cpu, 0.05),
    memory: top(apps, (g) => g.privateWs, 0),
    io: top(apps, (g) => (g.ioReadBps === null && g.ioWriteBps === null ? null : ioOf(g)), 1024),
    gpu: top(apps, (g) => g.gpu, 0.5),
  };
}

const BROWSERS = ["chrome.exe", "msedge.exe", "firefox.exe", "brave.exe", "opera.exe", "vivaldi.exe"];

/** Browsers' combined memory, for the "close tabs you don't need" suggestion. */
export function browserMemory(apps: AppGroup[]): { names: string[]; bytes: number; processes: number } {
  const b = apps.filter((g) => BROWSERS.some((n) => g.id.endsWith(`\\${n}`)));
  return { names: b.map((g) => g.name), bytes: b.reduce((s, g) => s + g.privateWs, 0), processes: b.reduce((s, g) => s + g.processCount, 0) };
}

export interface MemPart {
  key: "inUse" | "compressed" | "modified" | "standby" | "free";
  label: string;
  bytes: number;
  explain: string;
}

/**
 * Splits physical memory into parts that add up to the total:
 * in use (minus the compression store), compression store, modified, standby (cache), free.
 */
export function memoryParts(m: { total: number; inUse: number; compressed: number | null; modified: number | null; standby: number | null; free: number | null }): MemPart[] {
  const compressed = Math.min(m.compressed ?? 0, m.inUse);
  const parts: MemPart[] = [
    { key: "inUse", label: "In use", bytes: m.inUse - compressed, explain: "Memory apps and Windows are actively using. Closing apps frees it." },
    { key: "compressed", label: "Compressed", bytes: compressed, explain: "Rarely used pages squeezed in RAM so they don't go to disk. Cheaper than paging." },
    { key: "modified", label: "Modified", bytes: m.modified ?? 0, explain: "Changed pages waiting to be written to disk before they can be reused." },
    { key: "standby", label: "Standby (cache)", bytes: m.standby ?? 0, explain: "Files and apps Windows keeps ready in case you need them again. Handed to apps instantly when they need it. This is good." },
    { key: "free", label: "Free", bytes: m.free ?? Math.max(0, m.total - m.inUse - (m.modified ?? 0) - (m.standby ?? 0)), explain: "Not used for anything. Windows prefers to use spare RAM as cache, so a small number here is normal." },
  ];
  return parts.filter((p) => p.bytes > 0 || p.key === "inUse");
}
