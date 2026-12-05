import { useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { useNavigate, useSearchParams } from "react-router-dom";
import { useQuery } from "@tanstack/react-query";
import { ChevronDown, ChevronRight, FolderOpen, Lock, ShieldAlert, ShieldCheck, X, XCircle, ListTree, List } from "lucide-react";
import { PageHeader } from "@/components/PageHeader";
import { Button, Input, Select, Tip, cx } from "@/components/ui";
import { StatusChip } from "@/components/Provenance";
import { EmptyState, LoadingBlock, ErrorState } from "@/components/States";
import { useTelemetry } from "@/lib/telemetry";
import { useCollectorDemand } from "@/lib/demand";
import { errorMessage, invoke, inTauri } from "@/lib/ipc";
import { runAction, type Issued } from "@/lib/actions";
import { usePalette } from "@/lib/palette";
import { toast } from "@/lib/toast";
import * as f from "@/lib/format";
import { buildTree, compare, matchesFilter, matchesSearch, type Filter, type ProcRow, type ProcessSection, type SortKey } from "./model";

const ROW = 30;

const COLUMNS: { key: SortKey; label: string; width: string; align?: "right"; title?: string }[] = [
  { key: "name", label: "Name", width: "minmax(220px,2fr)" },
  { key: "pid", label: "PID", width: "72px", align: "right" },
  { key: "cpu", label: "CPU", width: "68px", align: "right" },
  { key: "workingSet", label: "Memory", width: "92px", align: "right", title: "Working set: physical memory in use by the process" },
  { key: "privateBytes", label: "Private", width: "92px", align: "right", title: "Private bytes: memory committed only to this process" },
  { key: "io", label: "I/O", width: "100px", align: "right", title: "Read + write transfer rate across all devices (disk, network, other), like Task Manager's I/O columns" },
  { key: "gpu", label: "GPU", width: "62px", align: "right" },
  { key: "user", label: "User", width: "minmax(120px,1fr)" },
];
const GRID = COLUMNS.map((c) => c.width).join(" ");

const PRIORITIES = [
  { value: "idle", label: "Low" },
  { value: "below_normal", label: "Below normal" },
  { value: "normal", label: "Normal" },
  { value: "above_normal", label: "Above normal" },
  { value: "high", label: "High" },
];

interface Details {
  pid: number;
  name: string;
  exe: string | null;
  commandLine: string | null;
  commandLineNote: string | null;
  priority: string | null;
  description: string | null;
  company: string | null;
  product: string | null;
  version: string | null;
  signerNote: string;
}

function DetailsPanel({ p, onClose }: { p: ProcRow; onClose: () => void }) {
  const q = useQuery({
    queryKey: ["proc-details", p.key],
    queryFn: () => invoke<Details>("get_process_details", { pid: p.pid, createTime: p.createTime }),
    enabled: inTauri,
    retry: false,
  });
  const endTask = (tree: boolean) =>
    runAction(() => invoke<Issued>("prepare_end_process", { pid: p.pid, createTime: p.createTime, tree }), { confirmLabel: tree ? "End process tree" : "End task", danger: true });
  const setPriority = (priority: string) =>
    runAction(() => invoke<Issued>("prepare_set_priority", { pid: p.pid, createTime: p.createTime, priority }), { confirmLabel: "Change priority" }).then(() => q.refetch());
  const d = q.data;
  return (
    <aside aria-label={`Details for ${p.name}`} className="flex w-[360px] shrink-0 flex-col gap-3 overflow-y-auto border-l border-border bg-panel p-4">
      <div className="flex items-start justify-between gap-2">
        <div>
          <h2 className="break-all text-base font-semibold">{p.name}</h2>
          <div className="num text-xs text-muted">
            PID {p.pid} · parent {p.ppid}
          </div>
        </div>
        <button aria-label="Close details" onClick={onClose} className="rounded-md p-1 text-muted hover:bg-hover hover:text-text">
          <X className="size-4" />
        </button>
      </div>
      {p.protectedReason && (
        <div className="flex gap-2 rounded-xl border border-warn/40 bg-warn/10 p-3 text-xs">
          <Lock className="mt-0.5 size-4 shrink-0 text-warn" aria-hidden />
          <div>
            <div className="font-semibold">Protected process</div>
            <div className="text-muted">{p.protectedReason}</div>
          </div>
        </div>
      )}
      <div className="flex flex-wrap gap-2">
        <Tip label={p.protectedReason ?? (p.accessDenied ? "Windows may refuse this without administrator rights" : "Ask for confirmation, then end this process")}>
          <span>
            <Button variant="danger" size="sm" disabled={!!p.protectedReason} onClick={() => endTask(false)} icon={<XCircle className="size-3.5" />}>
              End task
            </Button>
          </span>
        </Tip>
        <Tip label={p.protectedReason ?? "End this process and every process it started"}>
          <span>
            <Button variant="danger" size="sm" disabled={!!p.protectedReason} onClick={() => endTask(true)}>
              End tree
            </Button>
          </span>
        </Tip>
        <Button
          size="sm"
          disabled={!p.exe}
          onClick={() => invoke("reveal_process", { pid: p.pid, createTime: p.createTime }).catch((e) => toast.error("Can't open location", errorMessage(e)))}
          icon={<FolderOpen className="size-3.5" />}
        >
          Open file location
        </Button>
      </div>
      {q.isLoading ? (
        <LoadingBlock rows={5} />
      ) : q.error ? (
        <ErrorState message={errorMessage(q.error)} onRetry={() => q.refetch()} />
      ) : d ? (
        <dl className="space-y-2 text-xs">
          <div>
            <dt className="text-muted">Description</dt>
            <dd>{d.description ?? "—"}</dd>
          </div>
          <div>
            <dt className="text-muted">Publisher (from version info)</dt>
            <dd>{d.company ?? "—"}</dd>
            <dd className="mt-0.5 text-[11px] text-muted">{d.signerNote}</dd>
          </div>
          <div>
            <dt className="text-muted">Version</dt>
            <dd className="num">{d.version ?? "—"}</dd>
          </div>
          <div>
            <dt className="text-muted">Path</dt>
            <dd className="selectable break-all">{d.exe ?? <span className="text-muted">Requires administrator</span>}</dd>
          </div>
          <div>
            <dt className="text-muted">Command line</dt>
            <dd className="selectable max-h-32 overflow-y-auto break-all rounded-md bg-hover p-2 font-mono text-[11px]">{d.commandLine ?? <span className="text-muted">{d.commandLineNote}</span>}</dd>
          </div>
          <div>
            <dt className="mb-1 text-muted">Priority</dt>
            <dd>
              {d.priority ? (
                <Select label="" value={d.priority} onChange={(v) => v !== d.priority && setPriority(v)} options={PRIORITIES.some((x) => x.value === d.priority) ? PRIORITIES : [{ value: d.priority, label: d.priority }, ...PRIORITIES]} />
              ) : (
                <span className="text-muted">Not readable without administrator</span>
              )}
            </dd>
          </div>
        </dl>
      ) : null}
      <dl className="grid grid-cols-2 gap-x-3 gap-y-1 border-t border-border pt-3 text-xs">
        <dt className="text-muted">Threads</dt>
        <dd className="num text-right">{p.threads}</dd>
        <dt className="text-muted">Handles</dt>
        <dd className="num text-right">{f.num(p.handles)}</dd>
        <dt className="text-muted">Session</dt>
        <dd className="num text-right">{p.session}</dd>
        <dt className="text-muted">Elevated</dt>
        <dd className="text-right">{p.elevated === null ? "Unknown" : p.elevated ? "Yes" : "No"}</dd>
        <dt className="text-muted">User</dt>
        <dd className="truncate text-right" title={p.user ?? ""}>
          {p.user ?? "Requires administrator"}
        </dd>
      </dl>
    </aside>
  );
}

export default function ProcessesPage() {
  useCollectorDemand("processes");
  const section = useTelemetry((s) => (s.sections as Record<string, unknown>).processes as ProcessSection | undefined);
  const error = useTelemetry((s) => s.errors.processes);
  const [params, setParams] = useSearchParams();
  const navigate = useNavigate();
  const [q, setQ] = useState("");
  const [filter, setFilter] = useState<Filter>("all");
  const [sort, setSort] = useState<{ key: SortKey; desc: boolean }>({ key: "cpu", desc: true });
  const [tree, setTree] = useState(false);
  const [collapsed, setCollapsed] = useState<Set<string>>(new Set());
  const selected = params.get("select");
  const setSelected = (k: string | null) => setParams(k ? { select: k } : {}, { replace: true });
  const scroller = useRef<HTMLDivElement>(null);
  const [scrollTop, setScrollTop] = useState(0);
  const [viewH, setViewH] = useState(600);

  const rows = section?.processes.value ?? [];
  const cmp = useMemo(() => compare(sort.key, sort.desc), [sort]);
  const visibleRows = useMemo(() => {
    const vis = (p: ProcRow) => matchesFilter(p, filter) && matchesSearch(p, q);
    if (tree) return buildTree(rows, cmp, collapsed, vis);
    return rows.filter(vis).sort(cmp).map((row) => ({ row, depth: 0, hasChildren: false }));
  }, [rows, filter, q, cmp, tree, collapsed]);

  const sel = rows.find((r) => r.key === selected) ?? null;
  const counts = useMemo(() => {
    const c: Record<Filter, number> = { all: rows.length, apps: 0, background: 0, windows: 0, mine: 0 };
    for (const r of rows) for (const k of ["apps", "background", "windows", "mine"] as Filter[]) if (matchesFilter(r, k)) c[k]++;
    return c;
  }, [rows]);

  // Palette: jump to a process.
  const register = usePalette((s) => s.register);
  const unregister = usePalette((s) => s.unregister);
  useEffect(() => {
    const top = rows.slice().sort((a, b) => a.name.localeCompare(b.name)).slice(0, 400);
    register("processes", top.map((p) => ({ id: `proc:${p.key}`, title: `${p.name} (PID ${p.pid})`, group: "Process", keywords: p.exe ?? "", run: () => navigate(`/processes?select=${encodeURIComponent(p.key)}`) })));
  }, [rows.length, register]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => () => unregister("processes"), [unregister]);

  useEffect(() => {
    const el = scroller.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setViewH(el.clientHeight));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  // Arriving with ?select= (e.g. from the command palette): scroll to it and focus the grid.
  const jumped = useRef<string | null>(null);
  useEffect(() => {
    if (!selected || jumped.current === selected || !scroller.current) return;
    const idx = visibleRows.findIndex((r) => r.row.key === selected);
    if (idx < 0) return;
    jumped.current = selected;
    scroller.current.scrollTop = Math.max(0, idx * ROW - scroller.current.clientHeight / 3);
    scroller.current.focus();
  }, [selected, visibleRows]);

  const start = Math.max(0, Math.floor(scrollTop / ROW) - 8);
  const end = Math.min(visibleRows.length, Math.ceil((scrollTop + viewH) / ROW) + 8);

  const onKey = (e: KeyboardEvent) => {
    const idx = visibleRows.findIndex((r) => r.row.key === selected);
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const n = Math.max(0, Math.min(visibleRows.length - 1, idx + (e.key === "ArrowDown" ? 1 : -1)));
      const r = visibleRows[n];
      if (r) {
        setSelected(r.row.key);
        const el = scroller.current;
        if (el) {
          const top = n * ROW;
          if (top < el.scrollTop) el.scrollTop = top;
          else if (top + ROW > el.scrollTop + el.clientHeight - ROW) el.scrollTop = top - el.clientHeight + ROW * 2;
        }
      }
    } else if (e.key === "Delete" && sel && !sel.protectedReason) {
      e.preventDefault();
      void runAction(() => invoke<Issued>("prepare_end_process", { pid: sel.pid, createTime: sel.createTime, tree: false }), { confirmLabel: "End task", danger: true });
    } else if ((e.key === "ArrowRight" || e.key === "ArrowLeft") && tree && sel) {
      setCollapsed((c) => {
        const n = new Set(c);
        if (e.key === "ArrowLeft") n.add(sel.key);
        else n.delete(sel.key);
        return n;
      });
    }
  };

  const header = (
    <div role="row" className="sticky top-0 z-10 grid border-b border-border bg-panel text-xs text-muted" style={{ gridTemplateColumns: GRID }}>
      {COLUMNS.map((c) => (
        <button
          key={c.key}
          role="columnheader"
          aria-sort={sort.key === c.key ? (sort.desc ? "descending" : "ascending") : "none"}
          title={c.title}
          onClick={() => setSort((s) => ({ key: c.key, desc: s.key === c.key ? !s.desc : c.key !== "name" && c.key !== "user" }))}
          className={cx("px-2 py-2 hover:text-text", c.align === "right" ? "text-right" : "text-left", sort.key === c.key && "text-text")}
        >
          {c.label}
          {sort.key === c.key ? (sort.desc ? " ↓" : " ↑") : ""}
        </button>
      ))}
    </div>
  );

  return (
    <div className="flex h-full">
      <div className="flex min-w-0 flex-1 flex-col">
        <div className="px-6 pt-5">
          <PageHeader
            title="Processes"
            description="Every running process. Ending one always asks first; critical Windows processes are locked."
            actions={section && <StatusChip reading={section.processes} />}
          />
          <div className="mb-3 flex flex-wrap items-center gap-2">
            <Input data-page-search placeholder="Search name, PID, path or user (Ctrl+F)" value={q} onChange={(e) => setQ(e.target.value)} className="w-80" aria-label="Search processes" />
            <div role="radiogroup" aria-label="Filter" className="flex rounded-[10px] border border-border bg-panel-2 p-0.5">
              {(["all", "apps", "background", "windows", "mine"] as Filter[]).map((k) => (
                <button key={k} role="radio" aria-checked={filter === k} onClick={() => setFilter(k)} className={cx("rounded-[8px] px-3 py-1 text-xs capitalize", filter === k ? "bg-hover text-text" : "text-muted hover:text-text")}>
                  {k === "mine" ? "Mine" : k} <span className="num text-muted">{counts[k]}</span>
                </button>
              ))}
            </div>
            <Button size="sm" variant={tree ? "primary" : "secondary"} onClick={() => setTree((t) => !t)} icon={tree ? <ListTree className="size-3.5" /> : <List className="size-3.5" />} aria-pressed={tree}>
              Tree view
            </Button>
            <div className="flex-1" />
            <span className="text-xs text-muted">{visibleRows.length} shown</span>
          </div>
        </div>
        {error && !section ? (
          <div className="px-6">
            <ErrorState message={error} />
          </div>
        ) : !section ? (
          <div className="px-6">
            <LoadingBlock rows={10} label="Loading processes" />
          </div>
        ) : visibleRows.length === 0 ? (
          <div className="px-6">
            <EmptyState title="No processes match" body="Try another filter or clear the search." />
          </div>
        ) : (
          <div
            ref={scroller}
            role="grid"
            aria-label="Processes"
            aria-rowcount={visibleRows.length}
            tabIndex={0}
            onKeyDown={onKey}
            onScroll={(e) => setScrollTop(e.currentTarget.scrollTop)}
            className="mx-6 mb-4 min-h-0 flex-1 overflow-auto rounded-[14px] border border-border bg-panel"
          >
            {header}
            <div style={{ height: visibleRows.length * ROW, position: "relative" }}>
              {visibleRows.slice(start, end).map(({ row: p, depth, hasChildren }, i) => {
                const idx = start + i;
                const isSel = p.key === selected;
                return (
                  <div
                    key={p.key}
                    role="row"
                    aria-rowindex={idx + 1}
                    aria-selected={isSel}
                    onClick={() => setSelected(p.key)}
                    onDoubleClick={() => setSelected(p.key)}
                    className={cx("absolute left-0 right-0 grid cursor-default items-center text-[13px]", isSel ? "bg-accent/15" : idx % 2 ? "bg-panel-2/40 hover:bg-hover" : "hover:bg-hover")}
                    style={{ top: idx * ROW, height: ROW, gridTemplateColumns: GRID }}
                  >
                    <div role="gridcell" className="flex min-w-0 items-center gap-1.5 px-2" style={{ paddingLeft: 8 + depth * 16 }}>
                      {tree && (
                        <button
                          aria-label={collapsed.has(p.key) ? "Expand" : "Collapse"}
                          tabIndex={-1}
                          className={cx("text-muted", !hasChildren && "invisible")}
                          onClick={(e) => {
                            e.stopPropagation();
                            setCollapsed((c) => {
                              const n = new Set(c);
                              if (n.has(p.key)) n.delete(p.key);
                              else n.add(p.key);
                              return n;
                            });
                          }}
                        >
                          {collapsed.has(p.key) ? <ChevronRight className="size-3.5" /> : <ChevronDown className="size-3.5" />}
                        </button>
                      )}
                      {p.protectedReason ? (
                        <Lock className="size-3.5 shrink-0 text-warn" aria-label="Protected" />
                      ) : p.elevated ? (
                        <ShieldCheck className="size-3.5 shrink-0 text-muted" aria-label="Elevated" />
                      ) : p.accessDenied ? (
                        <ShieldAlert className="size-3.5 shrink-0 text-muted" aria-label="Details need administrator" />
                      ) : (
                        <span className="w-3.5 shrink-0" />
                      )}
                      <span className="truncate">{p.name}</span>
                    </div>
                    <div role="gridcell" className="num px-2 text-right text-muted">
                      {p.pid}
                    </div>
                    <div role="gridcell" className={cx("num px-2 text-right", (p.cpu ?? 0) >= 50 && "text-warn")}>
                      {p.cpu === null ? "—" : p.cpu.toFixed(1)}
                    </div>
                    <div role="gridcell" className="num px-2 text-right">
                      {f.bytes(p.workingSet)}
                    </div>
                    <div role="gridcell" className="num px-2 text-right text-muted">
                      {f.bytes(p.privateBytes)}
                    </div>
                    <div role="gridcell" className="num px-2 text-right text-muted">
                      {p.ioReadBps === null ? "—" : f.rate((p.ioReadBps ?? 0) + (p.ioWriteBps ?? 0))}
                    </div>
                    <div role="gridcell" className="num px-2 text-right text-muted">
                      {p.gpu === null ? "—" : `${p.gpu.toFixed(0)}%`}
                    </div>
                    <div role="gridcell" className="truncate px-2 text-xs text-muted" title={p.user ?? "Requires administrator"}>
                      {p.user ? p.user.split("\\").pop() : "—"}
                    </div>
                  </div>
                );
              })}
            </div>
          </div>
        )}
      </div>
      {sel && <DetailsPanel key={sel.key} p={sel} onClose={() => setSelected(null)} />}
      {selected && !sel && section && (
        <aside className="w-[360px] shrink-0 border-l border-border bg-panel p-4 text-sm text-muted">
          The selected process has exited.
          <Button size="sm" className="mt-3" onClick={() => setSelected(null)}>
            Close
          </Button>
        </aside>
      )}
    </div>
  );
}
