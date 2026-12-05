// Pure process-table logic: filtering, sorting, tree building. Unit-tested.
import type { Reading } from "@/lib/reading";
import type { AppGroup, Change, Headline } from "@/features/toolkit/types";

export interface ProcRow {
  key: string;
  pid: number;
  ppid: number;
  name: string;
  createTime: string;
  threads: number;
  handles: number;
  session: number;
  cpu: number | null;
  workingSet: number;
  /** Private working set (Task Manager's "Memory" column). */
  privateWs: number;
  privateBytes: number;
  ioReadBps: number | null;
  ioWriteBps: number | null;
  gpu: number | null;
  exe: string | null;
  user: string | null;
  elevated: boolean | null;
  critical: boolean | null;
  accessDenied: boolean;
  hasWindow: boolean;
  isWindows: boolean;
  mine: boolean;
  protectedReason: string | null;
}

export interface ProcessSection {
  processes: Reading<ProcRow[]>;
  currentUser: string | null;
  selfPid: number;
  apps: AppGroup[];
  headline: Headline;
  changes: Change[];
  watchingSince: number | null;
  inUse: number | null;
}

export type Filter = "all" | "apps" | "background" | "windows" | "mine";
export type SortKey = "name" | "pid" | "cpu" | "workingSet" | "privateBytes" | "io" | "gpu" | "user";

export function matchesFilter(p: ProcRow, f: Filter): boolean {
  switch (f) {
    case "apps":
      return p.hasWindow;
    case "windows":
      return p.isWindows && !p.hasWindow;
    case "background":
      return !p.hasWindow && !p.isWindows;
    case "mine":
      return p.mine;
    default:
      return true;
  }
}

export function matchesSearch(p: ProcRow, q: string): boolean {
  if (!q) return true;
  const s = q.toLowerCase();
  return p.name.toLowerCase().includes(s) || String(p.pid) === s || (p.exe?.toLowerCase().includes(s) ?? false) || (p.user?.toLowerCase().includes(s) ?? false);
}

function sortValue(p: ProcRow, k: SortKey): number | string {
  switch (k) {
    case "name":
      return p.name.toLowerCase();
    case "pid":
      return p.pid;
    case "cpu":
      return p.cpu ?? -1;
    case "workingSet":
      return p.workingSet;
    case "privateBytes":
      return p.privateBytes;
    case "io":
      return (p.ioReadBps ?? 0) + (p.ioWriteBps ?? 0);
    case "gpu":
      return p.gpu ?? -1;
    case "user":
      return (p.user ?? "~").toLowerCase();
  }
}

export function compare(k: SortKey, desc: boolean) {
  return (a: ProcRow, b: ProcRow) => {
    const va = sortValue(a, k);
    const vb = sortValue(b, k);
    const c = va < vb ? -1 : va > vb ? 1 : a.pid - b.pid;
    return desc ? -c : c;
  };
}

export interface TreeRow {
  row: ProcRow;
  depth: number;
  hasChildren: boolean;
}

/**
 * Flattens processes into a tree. A process is a child only if its parent PID
 * exists and the parent started before it (PID reuse guard).
 */
export function buildTree(rows: ProcRow[], cmp: (a: ProcRow, b: ProcRow) => number, collapsed: Set<string>, visible: (p: ProcRow) => boolean): TreeRow[] {
  const byPid = new Map(rows.map((r) => [r.pid, r]));
  const children = new Map<string, ProcRow[]>();
  const roots: ProcRow[] = [];
  for (const r of rows) {
    const parent = byPid.get(r.ppid);
    if (parent && parent.pid !== r.pid && BigInt(parent.createTime) <= BigInt(r.createTime)) {
      const list = children.get(parent.key) ?? [];
      list.push(r);
      children.set(parent.key, list);
    } else {
      roots.push(r);
    }
  }
  // A subtree is shown if it or any descendant matches.
  const keep = new Map<string, boolean>();
  const check = (r: ProcRow): boolean => {
    const cached = keep.get(r.key);
    if (cached !== undefined) return cached;
    keep.set(r.key, false);
    const k = visible(r) || (children.get(r.key) ?? []).some(check);
    keep.set(r.key, k);
    return k;
  };
  const out: TreeRow[] = [];
  const walk = (r: ProcRow, depth: number) => {
    if (!check(r)) return;
    const kids = (children.get(r.key) ?? []).filter(check).sort(cmp);
    out.push({ row: r, depth, hasChildren: kids.length > 0 });
    if (!collapsed.has(r.key)) for (const c of kids) walk(c, depth + 1);
  };
  for (const r of roots.sort(cmp)) walk(r, 0);
  return out;
}
