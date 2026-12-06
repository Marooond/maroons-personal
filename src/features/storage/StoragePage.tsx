import { useEffect, useMemo, useRef, useState } from "react";
import { useSearchParams } from "react-router-dom";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { ChevronRight, Copy, FolderOpen, FolderSearch, HardDrive, Play, Plus, Square, Trash2, Undo2, X } from "lucide-react";
import { Page, PageHeader } from "@/components/PageHeader";
import { Bar, Button, Input, Panel, Select, TabPanel, Tabs, Toggle, Tip, cx, toneFor } from "@/components/ui";
import { StatusChip } from "@/components/Provenance";
import { EmptyState, ErrorState, LoadingBlock } from "@/components/States";
import { errorMessage, invoke, inTauri } from "@/lib/ipc";
import { runAction, type Issued } from "@/lib/actions";
import { cancelJob, useJob } from "@/lib/jobs";
import { toast } from "@/lib/toast";
import type { Reading } from "@/lib/reading";
import type { AppInfo, LogEntry } from "@/lib/types";
import { canUndo, type Removal } from "./undo";
import * as f from "@/lib/format";
import { squarify } from "./treemap";

interface Drive {
  root: string;
  label: string;
  fileSystem: string;
  driveType: string;
  total: number;
  free: number;
  usedPercent: number;
  model: string | null;
  media: string | null;
  bus: string | null;
  health: Reading<string>;
  smart: Reading<string>;
  bitlocker: Reading<string>;
}

function Drives() {
  const q = useQuery({ queryKey: ["drives"], queryFn: () => invoke<Drive[]>("get_drives"), enabled: inTauri, refetchInterval: 30_000 });
  if (q.isLoading) return <LoadingBlock rows={4} label="Reading drives" />;
  if (q.error) return <ErrorState message={errorMessage(q.error)} onRetry={() => q.refetch()} />;
  if (!q.data?.length) return <EmptyState title="No drives found" />;
  return (
    <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
      {q.data.map((d) => (
        <Panel key={d.root} title={`${d.root.replace("\\", "")} ${d.label || (d.driveType === "removable" ? "Removable drive" : "Local disk")}`} actions={<HardDrive className="size-4 text-muted" aria-hidden />}>
          <div className="mb-1 flex justify-between text-xs">
            <span className="text-muted">
              {f.bytes(d.total - d.free)} used of {f.bytes(d.total)}
            </span>
            <span className="num">{f.bytes(d.free)} free</span>
          </div>
          <Bar value={d.usedPercent} tone={toneFor(d.usedPercent, 90, 95)} label={`${d.root} used`} />
          <dl className="mt-3 grid grid-cols-[130px_1fr] gap-y-1.5 text-sm">
            <dt className="text-muted">Device</dt>
            <dd>{d.model ?? <span className="text-muted">Not matched</span>}</dd>
            <dt className="text-muted">Type</dt>
            <dd>
              {[d.media, d.bus].filter(Boolean).join(" · ") || "Unknown"} · {d.fileSystem} · {d.driveType}
            </dd>
            <dt className="text-muted">Health</dt>
            <dd className="flex items-center gap-2">
              {d.health.value ?? "N/A"} <StatusChip reading={d.health} />
            </dd>
            <dt className="text-muted">SMART / wear</dt>
            <dd className="flex items-center gap-2">
              {d.smart.value ?? <span className="text-muted">{d.smart.note}</span>} <StatusChip reading={d.smart} />
            </dd>
            <dt className="text-muted">BitLocker</dt>
            <dd className="flex items-center gap-2">
              {d.bitlocker.value ?? <span className="text-muted">{d.bitlocker.note}</span>} <StatusChip reading={d.bitlocker} />
            </dd>
          </dl>
        </Panel>
      ))}
    </div>
  );
}

interface Node {
  name: string;
  path: string;
  size: number;
  files: number;
  dirs: number;
  children: Node[];
  otherSize: number;
  skipped: boolean;
}
interface ScanSummary {
  root: Node;
  largestFiles: { path: string; size: number; modified: number }[];
  totalFiles: number;
  totalBytes: number;
  skippedDirs: number;
  skippedSample: string[];
  reparsePointsSkipped: number;
  cloudPlaceholders: number;
  cloudPlaceholderBytes: number;
  durationMs: number;
  cancelled: boolean;
}

const COLORS = ["--mp-accent", "--mp-blue", "--mp-ok", "--mp-warn", "--mp-crit"];

function Treemap({ node, onOpen }: { node: Node; onOpen: (n: Node) => void }) {
  const ref = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ w: 800, h: 320 });
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setSize({ w: el.clientWidth, h: el.clientHeight }));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  const items = [...node.children.map((c) => ({ key: c.path, value: c.size })), ...(node.otherSize > 0 ? [{ key: "__other", value: node.otherSize }] : [])];
  const files = node.size - node.children.reduce((a, c) => a + c.size, 0) - node.otherSize;
  if (files > 0) items.push({ key: "__files", value: files });
  const rects = squarify(items, 0, 0, size.w, size.h);
  return (
    <div ref={ref} className="relative h-80 w-full overflow-hidden rounded-xl border border-border bg-panel-2" aria-hidden>
      {rects.map((r, i) => {
        const child = node.children.find((c) => c.path === r.key);
        const label = r.key === "__other" ? "Other folders" : r.key === "__files" ? "Files here" : child?.name ?? "";
        const c = COLORS[i % COLORS.length]!;
        return (
          <button
            key={r.key}
            tabIndex={-1}
            onClick={() => child && child.dirs + child.files > 0 && onOpen(child)}
            title={`${label}: ${f.bytes(r.value)}`}
            className="absolute overflow-hidden border border-bg p-1 text-left text-[11px] hover:brightness-125"
            style={{ left: r.x, top: r.y, width: r.w, height: r.h, background: `color-mix(in srgb, var(${c}) ${r.key.startsWith("__") ? 12 : 28}%, var(--mp-panel))` }}
          >
            {r.w > 60 && r.h > 28 && (
              <>
                <div className="truncate font-semibold text-text">{label}</div>
                <div className="num text-muted">{f.bytes(r.value)}</div>
              </>
            )}
          </button>
        );
      })}
    </div>
  );
}

function Analyser({ home }: { home: string }) {
  const [path, setPath] = useState(home || "C:\\");
  const [jobId, setJobId] = useState<string | null>(null);
  const job = useJob<ScanSummary, { files: number; bytes: number; dirs: number }>(jobId);
  const [stack, setStack] = useState<Node[]>([]);
  const [drilling, setDrilling] = useState(false);
  useEffect(() => {
    if (job.state === "done") setStack([job.result.root]);
  }, [job.state]); // eslint-disable-line react-hooks/exhaustive-deps
  const start = async () => {
    try {
      setStack([]);
      setJobId(await invoke<string>("start_space_scan", { path }));
    } catch (e) {
      toast.error("Can't scan", errorMessage(e));
    }
  };
  const pick = async () => {
    const d = await openDialog({ directory: true, multiple: false, defaultPath: path });
    if (typeof d === "string") setPath(d);
  };
  const open = async (n: Node) => {
    setDrilling(true);
    try {
      const r = await invoke<{ root: Node }>("scan_folder_node", { path: n.path });
      setStack((s) => [...s, r.root]);
    } catch (e) {
      toast.error("Can't open folder", errorMessage(e));
    } finally {
      setDrilling(false);
    }
  };
  const cur = stack[stack.length - 1];
  const sum = job.state === "done" ? job.result : null;
  return (
    <div className="space-y-4">
      <Panel>
        <div className="flex flex-wrap items-end gap-2">
          <Input label="Folder or drive to scan" value={path} onChange={(e) => setPath(e.target.value)} className="w-96" />
          <Button onClick={pick} icon={<FolderSearch className="size-4" />}>
            Browse…
          </Button>
          {job.state === "running" ? (
            <Button variant="danger" onClick={() => jobId && cancelJob(jobId)} icon={<Square className="size-4" />}>
              Cancel
            </Button>
          ) : (
            <Button variant="primary" onClick={start} icon={<Play className="size-4" />}>
              Scan
            </Button>
          )}
        </div>
        <p className="mt-2 text-xs text-muted">Read-only. Links and junctions are not followed; OneDrive cloud-only files are never downloaded (their size is reported separately).</p>
        {job.state === "running" && (
          <div className="mt-3 text-sm" role="status" aria-live="polite">
            Scanning… <span className="num">{f.num(job.progress?.files ?? 0)}</span> files, <span className="num">{f.bytes(job.progress?.bytes ?? 0)}</span> in <span className="num">{f.num(job.progress?.dirs ?? 0)}</span> folders
          </div>
        )}
        {job.state === "failed" && <ErrorState message={job.error} onRetry={start} />}
        {job.state === "cancelled" && <p className="mt-3 text-sm text-warn">Scan cancelled.</p>}
        {sum && (
          <p className="mt-3 text-xs text-muted">
            {f.num(sum.totalFiles)} files, {f.bytes(sum.totalBytes)} in {(sum.durationMs / 1000).toFixed(1)} s · {sum.skippedDirs} folders Windows would not let us read · {sum.reparsePointsSkipped} links skipped ·{" "}
            {sum.cloudPlaceholders} cloud-only files ({f.bytes(sum.cloudPlaceholderBytes)}) not downloaded
          </p>
        )}
      </Panel>
      {cur && (
        <Panel
          title={
            <nav aria-label="Folder path" className="flex flex-wrap items-center gap-1 text-sm">
              {stack.map((n, i) => (
                <span key={n.path} className="flex items-center gap-1">
                  {i > 0 && <ChevronRight className="size-3 text-muted" aria-hidden />}
                  <button className={cx("hover:text-accent", i === stack.length - 1 && "font-semibold")} onClick={() => setStack((s) => s.slice(0, i + 1))}>
                    {n.name || n.path}
                  </button>
                </span>
              ))}
              <span className="num ml-2 text-xs font-normal text-muted">{f.bytes(cur.size)}</span>
            </nav>
          }
          actions={
            <Button size="sm" variant="ghost" onClick={() => invoke("reveal_path", { path: cur.path })} icon={<FolderOpen className="size-3.5" />}>
              Open in Explorer
            </Button>
          }
        >
          {drilling ? <LoadingBlock rows={4} /> : <Treemap node={cur} onOpen={open} />}
          <table className="mt-3 w-full text-sm">
            <caption className="sr-only">Largest folders in {cur.path}</caption>
            <thead className="text-left text-xs text-muted">
              <tr>
                <th className="py-1 font-normal">Folder</th>
                <th className="text-right font-normal">Size</th>
                <th className="text-right font-normal">Files</th>
                <th className="w-40 font-normal" />
              </tr>
            </thead>
            <tbody>
              {cur.children.map((c) => (
                <tr key={c.path} className="border-t border-border/60">
                  <td className="py-1">
                    <button className="hover:text-accent disabled:text-muted" disabled={c.skipped || c.dirs + c.files === 0} onClick={() => open(c)}>
                      {c.name}
                    </button>
                    {c.skipped && <span className="ml-2 text-xs text-warn">access denied</span>}
                  </td>
                  <td className="num text-right">{f.bytes(c.size)}</td>
                  <td className="num text-right text-muted">{f.num(c.files)}</td>
                  <td className="pl-3">
                    <Bar value={c.size} max={cur.size || 1} label={`${c.name} share`} />
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </Panel>
      )}
      {sum && sum.largestFiles.length > 0 && (
        <Panel title="Largest files">
          <table className="w-full text-sm">
            <tbody>
              {sum.largestFiles.slice(0, 50).map((x) => (
                <tr key={x.path} className="border-t border-border/60">
                  <td className="selectable truncate py-1 text-xs" title={x.path}>
                    {x.path}
                  </td>
                  <td className="num whitespace-nowrap pl-3 text-right">{f.bytes(x.size)}</td>
                  <td className="whitespace-nowrap pl-3 text-right text-xs text-muted">{f.dateTime(x.modified)}</td>
                  <td className="pl-2">
                    <button aria-label="Show in Explorer" className="text-muted hover:text-text" onClick={() => invoke("reveal_path", { path: x.path })}>
                      <FolderOpen className="size-3.5" />
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </Panel>
      )}
    </div>
  );
}

interface DupGroup {
  size: number;
  hash: string;
  files: { path: string; modified: number; created: number }[];
  wasted: number;
}
interface DupResult {
  groups: DupGroup[];
  filesScanned: number;
  bytesHashed: number;
  cloudPlaceholdersSkipped: number;
  hardLinksIgnored: number;
  unreadable: number;
}

function Duplicates({ home }: { home: string }) {
  const [roots, setRoots] = useState<string[]>(home ? [`${home}\\Downloads`, `${home}\\Pictures`] : []);
  const [minMb, setMinMb] = useState(1);
  const [inclApp, setInclApp] = useState(false);
  const [jobId, setJobId] = useState<string | null>(null);
  const job = useJob<DupResult, { stage: number; files: number; hashedBytes: number }>(jobId);
  const [sel, setSel] = useState<Set<string>>(new Set());
  const [hidden, setHidden] = useState<Set<string>>(new Set());
  const add = async () => {
    const d = await openDialog({ directory: true, multiple: false });
    if (typeof d === "string" && !roots.includes(d)) setRoots((r) => [...r, d]);
  };
  const start = async () => {
    try {
      setSel(new Set());
      setHidden(new Set());
      setJobId(await invoke<string>("start_duplicate_scan", { roots, minSize: Math.round(minMb * 1024 * 1024), includeAppFolders: inclApp }));
    } catch (e) {
      toast.error("Can't scan", errorMessage(e));
    }
  };
  const groups = job.state === "done" ? job.result.groups.filter((g) => !g.files.every((x) => hidden.has(x.path))) : [];
  const toggle = (p: string) =>
    setSel((s) => {
      const n = new Set(s);
      if (n.has(p)) n.delete(p);
      else n.add(p);
      return n;
    });
  const keep = (g: DupGroup, which: "oldest" | "newest") => {
    const sorted = g.files.slice().sort((a, b) => a.modified - b.modified);
    const keeper = which === "oldest" ? sorted[0]! : sorted[sorted.length - 1]!;
    setSel((s) => {
      const n = new Set(s);
      for (const x of g.files) {
        if (x.path === keeper.path) n.delete(x.path);
        else n.add(x.path);
      }
      return n;
    });
  };
  const allSelectedGroups = groups.filter((g) => g.files.every((x) => sel.has(x.path)));
  const selBytes = groups.reduce((a, g) => a + g.files.filter((x) => sel.has(x.path)).length * g.size, 0);
  const remove = async (permanent: boolean) => {
    if (allSelectedGroups.length) {
      toast.error("Keep at least one copy", `${allSelectedGroups.length} group(s) have every copy selected.`);
      return;
    }
    const paths = [...sel];
    const r = await runAction(() => invoke<Issued>("prepare_delete_files", { paths, permanent }), { confirmLabel: permanent ? "Delete permanently" : "Move to Recycle Bin", danger: true });
    if (r) {
      setHidden((h) => new Set([...h, ...paths]));
      setSel(new Set());
    }
  };
  const stages = ["Listing files", "Comparing first and last 64 KB", "Confirming with full BLAKE3 hash"];
  return (
    <div className="space-y-4">
      <Panel>
        <div className="mb-2 text-xs text-muted">Folders to search (Windows and Program Files are always excluded; AppData is excluded unless you include app folders)</div>
        <ul className="mb-2 space-y-1">
          {roots.map((r) => (
            <li key={r} className="flex items-center justify-between rounded-lg bg-panel-2 px-3 py-1.5 text-sm">
              <span className="selectable truncate">{r}</span>
              <button aria-label={`Remove ${r}`} className="text-muted hover:text-crit" onClick={() => setRoots((x) => x.filter((y) => y !== r))}>
                <X className="size-4" />
              </button>
            </li>
          ))}
        </ul>
        <div className="flex flex-wrap items-end gap-3">
          <Button size="sm" onClick={add} icon={<Plus className="size-3.5" />}>
            Add folder
          </Button>
          <Input label="Minimum size (MB)" type="number" min={0} step={0.5} value={minMb} onChange={(e) => setMinMb(Number(e.target.value))} className="w-28" />
          <div className="w-64">
            <Toggle label="Include app folders (AppData)" checked={inclApp} onChange={setInclApp} />
          </div>
          <div className="flex-1" />
          {job.state === "running" ? (
            <Button variant="danger" onClick={() => jobId && cancelJob(jobId)} icon={<Square className="size-4" />}>
              Cancel
            </Button>
          ) : (
            <Button variant="primary" disabled={!roots.length} onClick={start} icon={<Copy className="size-4" />}>
              Find duplicates
            </Button>
          )}
        </div>
        {job.state === "running" && (
          <p className="mt-3 text-sm" role="status" aria-live="polite">
            {stages[job.progress?.stage ?? 0]}… <span className="num">{f.num(job.progress?.files ?? 0)}</span> files, <span className="num">{f.bytes(job.progress?.hashedBytes ?? 0)}</span> hashed
          </p>
        )}
        {job.state === "failed" && <ErrorState message={job.error} onRetry={start} />}
      </Panel>
      {job.state === "done" && (
        <Panel
          title={`${groups.length} duplicate groups · ${f.bytes(groups.reduce((a, g) => a + g.wasted, 0))} in extra copies`}
          actions={
            <>
              <span className="text-xs text-muted">
                {sel.size} selected ({f.bytes(selBytes)})
              </span>
              <Button size="sm" variant="primary" disabled={!sel.size} onClick={() => remove(false)} icon={<Trash2 className="size-3.5" />}>
                Move selected to Recycle Bin
              </Button>
              <Tip label="Skips the Recycle Bin. Cannot be undone.">
                <span>
                  <Button size="sm" variant="danger" disabled={!sel.size} onClick={() => remove(true)}>
                    Delete permanently…
                  </Button>
                </span>
              </Tip>
            </>
          }
        >
          <p className="mb-3 text-xs text-muted">
            {f.num(job.result.filesScanned)} files compared · exact matches only (same size and same BLAKE3 hash) · {job.result.hardLinksIgnored} hard links ignored (same file, not a copy) · {job.result.cloudPlaceholdersSkipped} cloud-only
            files skipped · {job.result.unreadable} unreadable. Nothing is selected for you; the “Keep oldest/newest” buttons only tick boxes.
          </p>
          {groups.length === 0 && <EmptyState title="No duplicates found" />}
          <div className="space-y-3">
            {groups.slice(0, 300).map((g) => (
              <div key={g.hash} className={cx("rounded-xl border p-3", g.files.every((x) => sel.has(x.path)) ? "border-crit" : "border-border")}>
                <div className="mb-2 flex flex-wrap items-center gap-2 text-xs">
                  <span className="font-semibold">
                    {g.files.length} copies × {f.bytes(g.size)}
                  </span>
                  <span className="text-muted">({f.bytes(g.wasted)} extra)</span>
                  <div className="flex-1" />
                  <Button size="sm" variant="ghost" onClick={() => keep(g, "oldest")}>
                    Keep oldest
                  </Button>
                  <Button size="sm" variant="ghost" onClick={() => keep(g, "newest")}>
                    Keep newest
                  </Button>
                </div>
                <ul className="space-y-1">
                  {g.files.map((x) => (
                    <li key={x.path} className="flex items-center gap-2 text-xs">
                      <input type="checkbox" aria-label={`Select ${x.path} for removal`} checked={sel.has(x.path)} onChange={() => toggle(x.path)} />
                      <span className={cx("selectable flex-1 truncate", sel.has(x.path) && "text-crit line-through")} title={x.path}>
                        {x.path}
                      </span>
                      <span className="whitespace-nowrap text-muted">{f.dateTime(x.modified)}</span>
                      <button aria-label="Show in Explorer" className="text-muted hover:text-text" onClick={() => invoke("reveal_path", { path: x.path })}>
                        <FolderOpen className="size-3.5" />
                      </button>
                    </li>
                  ))}
                </ul>
                {g.files.every((x) => sel.has(x.path)) && <p className="mt-1 text-xs text-crit">Every copy is selected. Keep at least one.</p>}
              </div>
            ))}
          </div>
        </Panel>
      )}
    </div>
  );
}

interface CatPreview {
  category: { id: string; name: string; description: string; whatYouLose: string; tier: string; minAgeHours: number | null; requiresClosed: string[] };
  available: boolean;
  blockedReason: string | null;
  files: number;
  bytes: number;
  sample: [string, number][];
}

function Cleanup() {
  const qc = useQueryClient();
  const [jobId, setJobId] = useState<string | null>(null);
  const job = useJob<{ categories: CatPreview[]; recycleBin: { bytes: number; items: number } | null }, { categoriesDone: number }>(jobId);
  const [sel, setSel] = useState<Set<string>>(new Set());
  const [openCat, setOpenCat] = useState<string | null>(null);
  const [permanent, setPermanent] = useState(false);
  const history = useQuery({
    queryKey: ["cleanup-history"],
    queryFn: async () => {
      const [a, b] = await Promise.all([invoke<LogEntry[]>("get_events", { kindPrefix: "cleanup.", limit: 20 }), invoke<LogEntry[]>("get_events", { kindPrefix: "files.", limit: 20 })]);
      return [...a, ...b].sort((x, y) => y.id - x.id).slice(0, 20);
    },
    enabled: inTauri,
  });
  const undone = useQuery({ queryKey: ["cleanup-undone"], queryFn: () => invoke<number[]>("get_undone_removals"), enabled: inTauri });
  const refreshAll = () => {
    for (const k of ["cleanup-history", "cleanup-undone", "safety-net", "recycle-bin"]) void qc.invalidateQueries({ queryKey: [k] });
  };
  const undo = async (id: number) => {
    const r = await runAction(() => invoke<Issued>("prepare_undo_removal", { logId: id }), { confirmLabel: "Put back" });
    if (r) refreshAll();
  };
  const scan = async () => {
    try {
      setJobId(await invoke<string>("start_cleanup_preview"));
    } catch (e) {
      toast.error("Can't scan", errorMessage(e));
    }
  };
  useEffect(() => {
    if (job.state === "done") setSel(new Set(job.result.categories.filter((c) => c.available && c.files > 0).map((c) => c.category.id)));
  }, [job.state]); // eslint-disable-line react-hooks/exhaustive-deps
  // Measuring is read-only and quick, so start it when the tab opens.
  useEffect(() => {
    if (inTauri) void scan();
  }, []); // eslint-disable-line react-hooks/exhaustive-deps
  const cats = job.state === "done" ? job.result.categories : [];
  const total = cats.filter((c) => sel.has(c.category.id)).reduce((a, c) => a + c.bytes, 0);
  const clean = async () => {
    if (!jobId) return;
    const r = await runAction(() => invoke<Issued>("prepare_cleanup", { previewId: jobId, categories: [...sel], permanent }), { confirmLabel: permanent ? "Delete permanently" : "Move to Recycle Bin", danger: permanent });
    if (r) {
      qc.invalidateQueries({ queryKey: ["cleanup-history"] });
      setJobId(null);
    }
  };
  const emptyBin = async () => {
    const r = await runAction(() => invoke<Issued>("prepare_empty_recycle_bin"), { confirmLabel: "Empty Recycle Bin", danger: true });
    if (r) {
      qc.invalidateQueries({ queryKey: ["cleanup-history"] });
      setJobId(null);
    }
  };
  return (
    <div className="space-y-4">
      <Panel
        title="Temporary files and caches"
        actions={
          <Button variant="primary" onClick={scan} loading={job.state === "running"} icon={<FolderSearch className="size-4" />}>
            {job.state === "done" ? "Scan again" : "Scan"}
          </Button>
        }
      >
        <p className="text-xs text-muted">
          Known-safe locations only. Your Documents, Desktop, Pictures, Music, Videos and Downloads are never touched. Browser caches are cleaned only while that browser is closed (cookies, passwords and history are never touched).
          Files go to the Recycle Bin unless you choose permanent deletion.
        </p>
        {job.state === "running" && (
          <p className="mt-3 text-sm" role="status">
            Measuring… {job.progress?.categoriesDone ?? 0} categories done
          </p>
        )}
        {job.state === "done" && (
          <div className="mt-3 space-y-2">
            {cats.map((c) => (
              <div key={c.category.id} className={cx("rounded-xl border p-3", c.available ? "border-border" : "border-border/50 opacity-70")}>
                <div className="flex items-start gap-3">
                  <input type="checkbox" className="mt-1" aria-label={`Clean ${c.category.name}`} disabled={!c.available || c.files === 0} checked={sel.has(c.category.id)} onChange={() => setSel((s) => (s.has(c.category.id) ? new Set([...s].filter((x) => x !== c.category.id)) : new Set([...s, c.category.id])))} />
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-2">
                      <span className="text-sm font-semibold">{c.category.name}</span>
                      <span className="rounded-full bg-ok/15 px-2 text-[10px] font-semibold text-ok">SAFE</span>
                    </div>
                    <div className="text-xs text-muted">{c.category.description}</div>
                    <div className="text-xs text-muted">
                      <span className="text-text">What you lose:</span> {c.category.whatYouLose}
                    </div>
                    {c.blockedReason && <div className="mt-1 text-xs text-warn">{c.blockedReason}</div>}
                  </div>
                  <div className="text-right">
                    <div className="num text-sm font-semibold">{c.available ? f.bytes(c.bytes) : "—"}</div>
                    <div className="num text-xs text-muted">{c.available ? `${f.num(c.files)} files` : ""}</div>
                    {c.available && c.files > 0 && (
                      <button className="text-xs text-accent hover:underline" aria-expanded={openCat === c.category.id} onClick={() => setOpenCat(openCat === c.category.id ? null : c.category.id)}>
                        {openCat === c.category.id ? "Hide files" : "Show files"}
                      </button>
                    )}
                  </div>
                </div>
                {openCat === c.category.id && (
                  <ul className="mt-2 max-h-48 overflow-y-auto rounded-lg bg-panel-2 p-2 text-[11px]">
                    {c.sample.map(([p, s]) => (
                      <li key={p} className="flex justify-between gap-3">
                        <span className="selectable truncate" title={p}>
                          {p}
                        </span>
                        <span className="num whitespace-nowrap text-muted">{f.bytes(s)}</span>
                      </li>
                    ))}
                    {c.files > c.sample.length && <li className="text-muted">…and {f.num(c.files - c.sample.length)} smaller files</li>}
                  </ul>
                )}
              </div>
            ))}
            <div className="flex flex-wrap items-center gap-3 pt-2">
              <label className="flex items-center gap-2 text-xs">
                <input type="checkbox" checked={permanent} onChange={(e) => setPermanent(e.target.checked)} />
                Delete permanently instead (frees space now; cannot be undone)
              </label>
              <div className="flex-1" />
              <span className="text-sm">
                Selected: <span className="num font-semibold">{f.bytes(total)}</span>
              </span>
              <Button variant={permanent ? "danger" : "primary"} disabled={!sel.size} onClick={clean} icon={<Trash2 className="size-4" />}>
                Review and clean…
              </Button>
            </div>
          </div>
        )}
      </Panel>
      <ReviewDownloads onChange={refreshAll} />
      <Panel title="Recycle Bin">
        <RecycleBin onEmpty={emptyBin} />
      </Panel>
      <SafetyNet onChange={refreshAll} />
      <Panel title="Cleanup history">
        {history.data?.length ? (
          <ul className="space-y-2 text-xs">
            {history.data.map((e) => (
              <li key={e.id} className="rounded-lg bg-panel-2 p-2">
                <div className="flex items-center justify-between gap-2">
                  <span className={e.ok ? "text-text" : "text-crit"}>{e.summary}</span>
                  <span className="flex items-center gap-2 whitespace-nowrap text-muted">
                    {canUndo(e) && !undone.data?.includes(e.id) && (
                      <Button size="sm" variant="ghost" onClick={() => void undo(e.id)} icon={<Undo2 className="size-3.5" />}>
                        Undo…
                      </Button>
                    )}
                    {undone.data?.includes(e.id) && <span>Undone</span>}
                    {f.dateTime(e.ts)}
                  </span>
                </div>
                <HistoryDetails e={e} />
              </li>
            ))}
          </ul>
        ) : (
          <EmptyState title="No cleanups yet" body="Every run is logged here with exactly what was removed." />
        )}
      </Panel>
    </div>
  );
}


interface ReviewFile {
  path: string;
  size: number;
  modified: number;
  kind: string;
}

/** Review tier: old installers and archives in Downloads. Nothing is pre-selected. */
function ReviewDownloads({ onChange }: { onChange: () => void }) {
  const [days, setDays] = useState("90");
  const [sel, setSel] = useState<Set<string>>(new Set());
  const q = useQuery({
    queryKey: ["old-downloads", days],
    queryFn: () => invoke<{ folder: string; count: number; bytes: number; files: ReviewFile[] }>("get_old_downloads", { days: Number(days) }),
    enabled: inTauri,
  });
  const files = q.data?.files ?? [];
  const chosen = files.filter((x) => sel.has(x.path));
  const remove = async () => {
    const r = await runAction(() => invoke<Issued>("prepare_delete_files", { paths: chosen.map((x) => x.path), permanent: false }), { confirmLabel: "Move to Recycle Bin" });
    if (r) {
      setSel(new Set());
      void q.refetch();
      onChange();
    }
  };
  const toggle = (p: string) => setSel((s) => (s.has(p) ? new Set([...s].filter((x) => x !== p)) : new Set([...s, p])));
  return (
    <Panel
      title="Review: old installers and archives in Downloads"
      actions={<Select label="Not changed for" value={days} onChange={(v) => (setDays(v), setSel(new Set()))} options={[{ value: "30", label: "30 days" }, { value: "90", label: "90 days" }, { value: "180", label: "6 months" }, { value: "365", label: "1 year" }]} className="w-32" />}
    >
      <p className="mb-2 text-xs text-muted">
        Setup files, disk images and archives you probably already used. Nothing is selected for you: tick what you no longer need. Files go to the Recycle Bin and can be put back from the history below.
      </p>
      {q.isLoading ? (
        <LoadingBlock rows={3} />
      ) : q.error ? (
        <ErrorState message={errorMessage(q.error)} onRetry={() => void q.refetch()} />
      ) : !files.length ? (
        <p className="text-sm text-muted">Nothing like that older than {days} days in {q.data?.folder}.</p>
      ) : (
        <>
          <ul className="max-h-72 space-y-1 overflow-y-auto text-xs">
            {files.map((x) => (
              <li key={x.path} className="flex items-center gap-2 rounded-lg px-1 py-0.5 hover:bg-panel-2">
                <input type="checkbox" aria-label={`Select ${x.path}`} checked={sel.has(x.path)} onChange={() => toggle(x.path)} />
                <span className="w-20 shrink-0 text-muted">{x.kind}</span>
                <span className="selectable min-w-0 flex-1 truncate" title={x.path}>
                  {x.path}
                </span>
                <span className="whitespace-nowrap text-muted">{f.ago(x.modified)}</span>
                <span className="num w-20 whitespace-nowrap text-right">{f.bytes(x.size)}</span>
              </li>
            ))}
          </ul>
          <div className="mt-2 flex flex-wrap items-center gap-3 text-sm">
            <span className="text-muted">
              {f.num(q.data!.count)} file(s), {f.bytes(q.data!.bytes)}
              {q.data!.count > files.length ? ` (largest ${files.length} shown)` : ""}
            </span>
            <div className="flex-1" />
            <span>
              Selected: <span className="num font-semibold">{f.bytes(chosen.reduce((a, x) => a + x.size, 0))}</span>
            </span>
            <Button variant="primary" disabled={!chosen.length} onClick={() => void remove()} icon={<Trash2 className="size-4" />}>
              Move selected to Recycle Bin…
            </Button>
          </div>
        </>
      )}
    </Panel>
  );
}
function SafetyNet({ onChange }: { onChange: () => void }) {
  const q = useQuery({ queryKey: ["safety-net"], queryFn: () => invoke<{ id: string; drive: string; created: number; files: number; bytes: number }[]>("get_safety_net"), enabled: inTauri });
  const runs = (q.data ?? []).filter((r) => r.files > 0);
  if (!runs.length) return null;
  const act = async (id: string, restore: boolean) => {
    const r = await runAction(() => invoke<Issued>("prepare_safety_net", { runId: id, restore }), { confirmLabel: restore ? "Put back" : "Empty", danger: !restore });
    if (r) onChange();
  };
  return (
    <Panel title="Safety Net">
      <p className="mb-2 text-xs text-muted">
        Files too big for the Recycle Bin were moved here (a hidden folder on the same drive) instead of being deleted. They still use their space until emptied, and are emptied automatically after 7 days.
      </p>
      <ul className="space-y-2 text-sm">
        {runs.map((r) => (
          <li key={r.id} className="flex flex-wrap items-center justify-between gap-2 rounded-lg bg-panel-2 p-2">
            <span>
              {f.dateTime(r.created)} · drive {r.drive} · <span className="num">{f.num(r.files)}</span> file(s), <span className="num font-semibold">{f.bytes(r.bytes)}</span>
            </span>
            <span className="flex gap-2">
              <Button size="sm" onClick={() => void act(r.id, true)} icon={<Undo2 className="size-3.5" />}>
                Put back…
              </Button>
              <Button size="sm" variant="danger" onClick={() => void act(r.id, false)} icon={<Trash2 className="size-3.5" />}>
                Empty…
              </Button>
            </span>
          </li>
        ))}
      </ul>
    </Panel>
  );
}

function HistoryDetails({ e }: { e: LogEntry }) {
  const [open, setOpen] = useState(false);
  const r = (e.details as { result?: Removal })?.result;
  if (!r) return null;
  return (
    <div className="mt-1 text-muted">
      Estimated {f.bytes(r.estimatedBytes ?? 0)} · measured free-space change {r.measuredFreeSpaceChange == null ? "N/A" : f.bytes(r.measuredFreeSpaceChange)}
      {r.skippedInUse ? ` · ${r.skippedInUse} skipped (in use)` : ""}
      {r.safetyNet?.length ? ` · ${r.safetyNet.length} too big for the Recycle Bin, moved to the Safety Net` : ""}
      {r.removed && r.removed.length > 0 && (
        <>
          {" · "}
          <button className="text-accent hover:underline" onClick={() => setOpen((o) => !o)}>
            {open ? "hide" : `list ${r.removed.length} files`}
          </button>
          {open && (
            <ul className="mt-1 max-h-40 overflow-y-auto">
              {r.removed.slice(0, 1000).map(([p, s]) => (
                <li key={p} className="selectable truncate">
                  {p} ({f.bytes(s)})
                </li>
              ))}
            </ul>
          )}
        </>
      )}
    </div>
  );
}

function RecycleBin({ onEmpty }: { onEmpty: () => void }) {
  const q = useQuery({ queryKey: ["recycle-bin"], queryFn: () => invoke<{ bytes: number; items: number } | null>("get_recycle_bin"), enabled: inTauri, refetchInterval: 15_000 });
  if (!q.data) return <span className="text-sm text-muted">{q.isLoading ? "…" : "Could not read the Recycle Bin"}</span>;
  return (
    <div className="flex items-center justify-between text-sm">
      <span>
        <span className="num font-semibold">{f.bytes(q.data.bytes)}</span> in <span className="num">{f.num(q.data.items)}</span> items (all drives)
      </span>
      <Button variant="danger" disabled={q.data.items === 0} onClick={onEmpty} icon={<Trash2 className="size-4" />}>
        Empty Recycle Bin…
      </Button>
    </div>
  );
}

export default function StoragePage() {
  const [params, setParams] = useSearchParams();
  const tab = params.get("tab") ?? "drives";
  const info = useQuery({ queryKey: ["app-info"], queryFn: () => invoke<AppInfo>("get_app_info"), enabled: inTauri });
  const home = info.data?.homeDir ?? "";
  const key = useMemo(() => home, [home]);
  return (
    <Page>
      <PageHeader title="Storage" description="Why is it full? Drives and health, what takes space, duplicate files and safe cleanup. Deletions always ask first and go to the Recycle Bin by default." />
      <Tabs
        value={tab}
        onChange={(v) => setParams({ tab: v }, { replace: true })}
        tabs={[
          { value: "drives", label: "Drives" },
          { value: "analyser", label: "Space analyser" },
          { value: "duplicates", label: "Duplicates" },
          { value: "cleanup", label: "Clean up" },
        ]}
      >
        <TabPanel value="drives">
          <Drives />
        </TabPanel>
        <TabPanel value="analyser">{info.isLoading ? <LoadingBlock /> : <Analyser key={key} home={home} />}</TabPanel>
        <TabPanel value="duplicates">{info.isLoading ? <LoadingBlock /> : <Duplicates key={key} home={home} />}</TabPanel>
        <TabPanel value="cleanup">
          <Cleanup />
        </TabPanel>
      </Tabs>
    </Page>
  );
}
