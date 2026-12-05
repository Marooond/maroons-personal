import { Fragment, useMemo, useState } from "react";
import { useNavigate } from "react-router-dom";
import { useQuery } from "@tanstack/react-query";
import { Activity, ArrowDownUp, ChevronDown, ChevronRight, Cpu, FolderOpen, Gauge, HardDrive, MemoryStick, Sparkles, XCircle, Play, Square, TrendingUp } from "lucide-react";
import { Page, PageHeader } from "@/components/PageHeader";
import { Button, Panel, Toggle, cx } from "@/components/ui";
import { StatusChip } from "@/components/Provenance";
import { EmptyState, ErrorState, LoadingBlock } from "@/components/States";
import { LiveChart } from "@/components/LiveChart";
import { useTelemetry } from "@/lib/telemetry";
import { useCollectorDemand } from "@/lib/demand";
import { useSettings } from "@/lib/settings";
import { errorMessage, inTauri, invoke } from "@/lib/ipc";
import { toast } from "@/lib/toast";
import * as f from "@/lib/format";
import type { ProcessSection, ProcRow } from "@/features/processes/model";
import { askAiPath, blockedReason, closeApp, endApp, lowerPriority, revealApp } from "./appActions";
import { hotspots, sortApps, type AppSort } from "./model";
import type { AppGroup, Change, LeakWatch } from "./types";

const io = (g: AppGroup) => (g.ioReadBps ?? 0) + (g.ioWriteBps ?? 0);

function Hotspot({ title, icon, g, value, about }: { title: string; icon: React.ReactNode; g: AppGroup | null; value: string; about: string }) {
  const navigate = useNavigate();
  const ai = useSettings((s) => s.settings.ai.enabled);
  const blocked = g ? blockedReason(g) : null;
  return (
    <Panel className="min-w-0">
      <div className="mb-1 flex items-center gap-2 text-xs text-muted">
        {icon}
        {title}
      </div>
      {g ? (
        <>
          <div className="truncate text-base font-semibold" title={g.name}>
            {g.name}
          </div>
          <div className="num text-lg">{value}</div>
          <div className="mt-2 flex flex-wrap gap-1">
            <Button size="sm" variant="ghost" icon={<FolderOpen className="size-3.5" />} onClick={() => revealApp(g).catch((e) => toast.error("Can't open the location", errorMessage(e)))} disabled={!g.exe}>
              Open location
            </Button>
            <Button size="sm" variant="ghost" icon={<TrendingUp className="size-3.5 rotate-180" />} onClick={() => void lowerPriority(g)} disabled={!!blocked} title={blocked ?? undefined}>
              Lower priority
            </Button>
            <Button size="sm" variant="ghost" icon={<XCircle className="size-3.5" />} onClick={() => void endApp(g)} disabled={!!blocked} title={blocked ?? undefined}>
              End…
            </Button>
            {ai && (
              <Button size="sm" variant="ghost" icon={<Sparkles className="size-3.5" />} onClick={() => navigate(askAiPath(g, about))}>
                Ask AI why
              </Button>
            )}
          </div>
        </>
      ) : (
        <div className="text-sm text-muted">Nothing measurable yet</div>
      )}
    </Panel>
  );
}

function ChangeList({ changes, since, showWindows }: { changes: Change[]; since: number | null; showWindows: boolean }) {
  const list = changes.filter((c) => showWindows || !c.isWindows);
  const watched = since ? Math.round((Date.now() - since) / 1000) : 0;
  return (
    <Panel title="What changed in the last 60 s">
      {list.length === 0 ? (
        <p className="text-sm text-muted">{watched < 60 ? `Watching for ${watched} s so far — apps that start, spike or stop will appear here.` : "Nothing started, spiked or stopped in the last minute."}</p>
      ) : (
        <ul className="space-y-1.5 text-sm" aria-live="polite">
          {list.map((c, i) => (
            <li key={`${c.appId}-${c.atMs}-${i}`} className="flex items-start gap-2">
              {c.kind === "started" ? <Play className="mt-0.5 size-3.5 text-ok" aria-label="Started" /> : c.kind === "stopped" ? <Square className="mt-0.5 size-3.5 text-muted" aria-label="Stopped" /> : <TrendingUp className="mt-0.5 size-3.5 text-warn" aria-label="Spiked" />}
              <div className="min-w-0">
                <span className="font-medium">{c.name}</span> <span className="text-muted">{c.kind}</span>
                {c.detail && <span className="text-muted"> · {c.detail}</span>}
                <div className="text-[11px] text-muted">{f.ago(c.atMs)}</div>
              </div>
            </li>
          ))}
        </ul>
      )}
    </Panel>
  );
}

function LeakPanel({ apps }: { apps: AppGroup[] }) {
  const navigate = useNavigate();
  const q = useQuery({ queryKey: ["leak-watch"], queryFn: () => invoke<LeakWatch>("get_leak_watch"), enabled: inTauri, refetchInterval: 30_000 });
  const w = q.data;
  return (
    <Panel title="Leak watch">
      {!w ? (
        <LoadingBlock rows={2} />
      ) : w.flags.length === 0 ? (
        <p className="text-sm text-muted">
          {w.tracked === 0
            ? "Starting: the first memory sample of every process is taken within a minute of opening the app."
            : `No process is growing steadily. Watching ${w.tracked} processes once a minute${w.since ? ` since ${new Date(w.since).toLocaleTimeString()}` : ""}.`}{" "}
          A process is flagged only after {Math.round(w.minSpanMs / 60_000)} minutes of steady growth. Nothing is ever done automatically.
        </p>
      ) : (
        <ul className="space-y-3">
          {w.flags.map((l) => {
            const g = apps.find((a) => a.members.includes(l.key)) ?? null;
            const t0 = l.points[0]?.[0] ?? 0;
            return (
              <li key={l.key} className="rounded-xl bg-panel-2 p-3">
                <div className="flex items-baseline justify-between gap-2">
                  <div className="font-semibold">
                    {l.name} <span className="text-xs font-normal text-muted">PID {l.pid}</span>
                  </div>
                  <span className="text-xs text-warn">Possible memory leak</span>
                </div>
                <p className="text-xs text-muted">
                  Private memory grew from {f.bytes(l.growth.startBytes)} to {f.bytes(l.growth.endBytes)} over {f.duration(l.growth.spanMs / 1000)} (about {f.bytes(l.growth.bytesPerHour)}/hour, steady: R² {l.growth.r2.toFixed(2)}).
                  It may be normal for this app (e.g. a growing cache); restarting it releases the memory.
                </p>
                <LiveChart
                  compact
                  height={48}
                  label={`Private memory of ${l.name}`}
                  series={[{ key: `leak-${l.key}`, label: "Private bytes", color: "--mp-warn" }]}
                  data={{ t: l.points.map((p) => (p[0] - t0) / 1000), values: [l.points.map((p) => p[1])] }}
                  format={(v) => f.bytes(v)}
                />
                <div className="mt-2 flex gap-1">
                  {g && g.hasWindow && !g.isWindows && !blockedReason(g) && (
                    <Button size="sm" variant="ghost" onClick={() => void closeApp(g)}>
                      Close app…
                    </Button>
                  )}
                  <Button size="sm" variant="ghost" onClick={() => navigate(`/processes?select=${encodeURIComponent(l.key)}`)}>
                    Open in Processes
                  </Button>
                </div>
              </li>
            );
          })}
        </ul>
      )}
    </Panel>
  );
}

const COLS: { key: AppSort; label: string; title?: string }[] = [
  { key: "name", label: "App" },
  { key: "cpu", label: "CPU" },
  { key: "memory", label: "Memory", title: "Private working set, the figure Task Manager shows" },
  { key: "io", label: "Disk & I/O", title: "Read + write across all devices (disk, network, other)" },
  { key: "gpu", label: "GPU" },
];

function AppTable({ apps, rows, highlight }: { apps: AppGroup[]; rows: ProcRow[]; highlight: string | null }) {
  const [sort, setSort] = useState<{ key: AppSort; desc: boolean }>({ key: "cpu", desc: true });
  const [open, setOpen] = useState<Set<string>>(new Set());
  const byKey = useMemo(() => new Map(rows.map((r) => [r.key, r])), [rows]);
  const sorted = useMemo(() => sortApps(apps, sort.key, sort.desc), [apps, sort]);
  const toggle = (id: string) => setOpen((s) => (s.has(id) ? (s.delete(id), new Set(s)) : new Set(s.add(id))));
  return (
    <div className="overflow-x-auto">
      <table className="w-full text-sm">
        <caption className="sr-only">Apps using this PC, grouped</caption>
        <thead className="text-left text-xs text-muted">
          <tr>
            {COLS.map((c) => (
              <th key={c.key} scope="col" className={cx("py-1.5 font-normal whitespace-nowrap", c.key !== "name" && "pl-4 text-right")} aria-sort={sort.key === c.key ? (sort.desc ? "descending" : "ascending") : "none"}>
                <button className="inline-flex items-center gap-1 hover:text-text" title={c.title} onClick={() => setSort((s) => ({ key: c.key, desc: s.key === c.key ? !s.desc : c.key !== "name" }))}>
                  {c.label}
                  {sort.key === c.key && <ArrowDownUp className="size-3" aria-hidden />}
                </button>
              </th>
            ))}
            <th scope="col" className="whitespace-nowrap py-1.5 pl-4 text-right font-normal">
              <span className="inline-flex flex-col items-end gap-0.5">
                Network
                <StatusChip
                  reading={{
                    status: "permission_required",
                    source: "ETW kernel network tracing",
                    note: "Per-app network use needs administrator rights (kernel network tracing) and is not built into this version.",
                    sampledAt: 0,
                  }}
                />
              </span>
            </th>
          </tr>
        </thead>
        <tbody>
          {sorted.map((g) => {
            const isOpen = open.has(g.id);
            return (
              <Fragment key={g.id}>
                <tr className={cx("border-t border-border/60", highlight === g.id && "bg-accent/10")}>
                  <td className="max-w-[340px] py-1.5 pr-2">
                    <button className="flex min-w-0 items-center gap-1.5 text-left" onClick={() => toggle(g.id)} aria-expanded={isOpen} aria-label={`${g.name}, ${g.processCount} process(es). Show processes`}>
                      {isOpen ? <ChevronDown className="size-3.5 shrink-0" aria-hidden /> : <ChevronRight className="size-3.5 shrink-0" aria-hidden />}
                      <span className="truncate font-medium">{g.name}</span>
                      {g.processCount > 1 && <span className="shrink-0 text-xs text-muted">({g.processCount})</span>}
                      {g.isWindows && <span className="shrink-0 rounded bg-panel-2 px-1 text-[10px] text-muted">Windows</span>}
                    </button>
                  </td>
                  <td className="num whitespace-nowrap py-1.5 pl-4 text-right">{f.pct(g.cpu, 1)}</td>
                  <td className="num whitespace-nowrap py-1.5 pl-4 text-right">{f.bytes(g.privateWs)}</td>
                  <td className="num whitespace-nowrap py-1.5 pl-4 text-right">{g.ioReadBps === null && g.ioWriteBps === null ? "—" : f.rate(io(g))}</td>
                  <td className="num whitespace-nowrap py-1.5 pl-4 text-right">{g.gpu === null ? "—" : f.pct(g.gpu, 0)}</td>
                  <td className="py-1.5 pl-4 text-right text-muted">N/A</td>
                </tr>
                {isOpen &&
                  g.members.map((k) => {
                    const r = byKey.get(k);
                    if (!r) return null;
                    return (
                      <tr key={`${g.id}/${k}`} className="text-xs text-muted">
                        <td className="py-0.5 pl-7">
                          {r.name} <span className="num">· PID {r.pid}</span>
                        </td>
                        <td className="num whitespace-nowrap pl-4 text-right">{f.pct(r.cpu, 1)}</td>
                        <td className="num whitespace-nowrap pl-4 text-right">{f.bytes(r.privateWs)}</td>
                        <td className="num whitespace-nowrap pl-4 text-right">{r.ioReadBps === null ? "—" : f.rate((r.ioReadBps ?? 0) + (r.ioWriteBps ?? 0))}</td>
                        <td className="num whitespace-nowrap pl-4 text-right">{r.gpu === null ? "—" : f.pct(r.gpu, 0)}</td>
                        <td />
                      </tr>
                    );
                  })}
              </Fragment>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}

export default function RightNowPage() {
  useCollectorDemand("processes");
  const section = useTelemetry((s) => (s.sections as Record<string, unknown>).processes as ProcessSection | undefined);
  const error = useTelemetry((s) => s.errors.processes);
  const [showWindows, setShowWindows] = useState(true);
  const apps = useMemo(() => (section?.apps ?? []).filter((a) => showWindows || !a.isWindows), [section, showWindows]);
  const hot = useMemo(() => hotspots(section?.apps ?? []), [section]);
  const inUse = section?.inUse ?? null;

  return (
    <Page wide>
      <PageHeader title="Right Now" description="What is using your PC this second, grouped by app. Updated every 2 seconds from Windows' own counters." />
      {error && !section ? (
        <ErrorState message={String(error)} />
      ) : !section ? (
        <LoadingBlock rows={6} label="Reading processes" />
      ) : (
        <div className="space-y-4">
          <Panel>
            <div className="flex items-start gap-3">
              <Activity className="mt-1 size-5 shrink-0 text-accent" aria-hidden />
              <div className="min-w-0 flex-1">
                <p className="text-lg font-semibold" aria-live="polite">
                  {section.headline.text}
                </p>
                <p className="mt-1 text-xs text-muted">
                  Written from live numbers with fixed templates (not AI). {apps.length} apps · {section.processes.value?.length ?? 0} processes
                  {inUse !== null && ` · ${f.bytes(inUse)} of RAM in use`}
                </p>
              </div>
              <StatusChip reading={section.processes} />
            </div>
          </Panel>

          <div className="grid grid-cols-2 gap-3 xl:grid-cols-4">
            <Hotspot title="Top CPU" icon={<Cpu className="size-3.5" />} g={hot.cpu} value={hot.cpu ? f.pct(hot.cpu.cpu, 1) : ""} about="a lot of CPU" />
            <Hotspot title="Top memory" icon={<MemoryStick className="size-3.5" />} g={hot.memory} value={hot.memory ? f.bytes(hot.memory.privateWs) : ""} about="a lot of memory" />
            <Hotspot title="Top disk & I/O" icon={<HardDrive className="size-3.5" />} g={hot.io} value={hot.io ? f.rate(io(hot.io)) : ""} about="a lot of disk activity" />
            <Hotspot title="Top GPU" icon={<Gauge className="size-3.5" />} g={hot.gpu} value={hot.gpu ? f.pct(hot.gpu.gpu, 0) : ""} about="a lot of GPU" />
          </div>

          <div className="grid gap-4 xl:grid-cols-[minmax(0,2fr)_minmax(320px,1fr)]">
            <Panel title="Apps" actions={<Toggle label="Show Windows processes" checked={showWindows} onChange={setShowWindows} />}>
              {apps.length === 0 ? <EmptyState title="No apps" /> : <AppTable apps={apps} rows={section.processes.value ?? []} highlight={section.headline.appId} />}
            </Panel>
            <div className="space-y-4">
              <ChangeList changes={section.changes} since={section.watchingSince} showWindows={showWindows} />
              <LeakPanel apps={section.apps} />
            </div>
          </div>
        </div>
      )}
    </Page>
  );
}
