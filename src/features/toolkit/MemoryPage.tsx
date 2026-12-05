import { useMemo, useState } from "react";
import { useNavigate } from "react-router-dom";
import { useQuery } from "@tanstack/react-query";
import { AlertTriangle, CheckCircle2, ExternalLink, Globe, Info, Rocket, Scissors, XCircle } from "lucide-react";
import { Page, PageHeader } from "@/components/PageHeader";
import { Button, Panel, Select, Tip, cx } from "@/components/ui";
import { StatusChip } from "@/components/Provenance";
import { ErrorState, LoadingBlock } from "@/components/States";
import { LiveChart } from "@/components/LiveChart";
import { useTelemetry } from "@/lib/telemetry";
import { useCollectorDemand } from "@/lib/demand";
import { errorMessage, inTauri, invoke } from "@/lib/ipc";
import { runAction, type Issued } from "@/lib/actions";
import { toast } from "@/lib/toast";
import * as f from "@/lib/format";
import type { MemorySection } from "@/lib/types";
import type { ProcessSection } from "@/features/processes/model";
import { blockedReason, closeApp, restartApp } from "./appActions";
import { browserMemory, memoryParts } from "./model";
import type { AppGroup, AppUsage, LeakWatch, Pressure } from "./types";

const PART_COLOR: Record<string, string> = {
  inUse: "bg-accent",
  compressed: "bg-[#A78BFA]",
  modified: "bg-warn",
  standby: "bg-[#60A5FA]",
  free: "bg-panel-2",
};

function PressureCard({ p }: { p: Pressure }) {
  const levels = [
    { k: "enough", label: "Enough" },
    { k: "tight", label: "Getting tight" },
    { k: "short", label: "Short" },
  ] as const;
  const tone = p.level === "enough" ? "text-ok" : p.level === "tight" ? "text-warn" : "text-crit";
  return (
    <Panel>
      <div className="flex flex-wrap items-start justify-between gap-4">
        <div>
          <h2 className={cx("flex items-center gap-2 text-xl font-semibold", tone)} aria-live="polite">
            {p.level === "enough" ? <CheckCircle2 className="size-5" aria-hidden /> : <AlertTriangle className="size-5" aria-hidden />}
            {p.headline}
          </h2>
          <p className="mt-1 text-xs text-muted">Judged from real signals: available memory, commit charge, hard page faults and the compression store. Not a score.</p>
        </div>
        <ol className="flex overflow-hidden rounded-lg border border-border text-xs" aria-label="Memory pressure">
          {levels.map((l) => (
            <li key={l.k} aria-current={p.level === l.k ? "true" : undefined} className={cx("px-3 py-1.5", p.level === l.k ? "bg-panel-2 font-semibold text-text" : "text-muted")}>
              {l.label}
            </li>
          ))}
        </ol>
      </div>
      <ul className="mt-3 space-y-1.5 text-sm">
        {p.evidence.map((e) => (
          <li key={e.label} className="flex items-start gap-2">
            {e.ok ? <CheckCircle2 className="mt-0.5 size-4 shrink-0 text-ok" aria-label="OK" /> : <AlertTriangle className="mt-0.5 size-4 shrink-0 text-warn" aria-label="Warning" />}
            <span>
              <span className="font-medium">{e.label}:</span> {e.detail}
            </span>
          </li>
        ))}
      </ul>
    </Panel>
  );
}

function Breakdown({ m }: { m: MemorySection }) {
  const total = m.total.value ?? 0;
  const parts = memoryParts({
    total,
    inUse: m.inUse.value ?? 0,
    compressed: m.compressed?.value ?? null,
    modified: m.modified.value ?? null,
    standby: m.standby.value ?? null,
    free: m.free.value ?? null,
  });
  const used = m.usedPercent.value;
  const cacheUsed = m.pressure.cacheCountedAsUsedPercent;
  return (
    <Panel title="Where your memory is" actions={<StatusChip reading={m.total} />}>
      <div className="flex h-6 w-full overflow-hidden rounded-md" role="img" aria-label={parts.map((p) => `${p.label} ${f.bytes(p.bytes)}`).join(", ")}>
        {parts.map((p) => (
          <div key={p.key} className={PART_COLOR[p.key]} style={{ width: `${(p.bytes / Math.max(total, 1)) * 100}%` }} title={`${p.label}: ${f.bytes(p.bytes)}`} />
        ))}
      </div>
      <dl className="mt-3 grid gap-x-6 gap-y-2 text-sm sm:grid-cols-2">
        {parts.map((p) => (
          <div key={p.key} className="flex gap-2">
            <span className={cx("mt-1.5 size-2.5 shrink-0 rounded-sm", PART_COLOR[p.key])} aria-hidden />
            <div>
              <dt className="font-medium">
                {p.label} <span className="num font-normal">{f.bytes(p.bytes)}</span>
              </dt>
              <dd className="text-xs text-muted">{p.explain}</dd>
            </div>
          </div>
        ))}
      </dl>
      <div className="mt-4 rounded-xl bg-panel-2 p-3 text-sm">
        <p>
          <span className="font-semibold">{f.pct(used, 0)} used</span>, counting only memory apps can't have right now (like Task Manager).
          {cacheUsed !== null && cacheUsed - (used ?? 0) > 10 && (
            <>
              {" "}
              Tools that also count cache as used would say <span className="font-semibold">{f.pct(cacheUsed, 0)}</span>. That cache is a good thing: Windows keeps recently used files ready in spare RAM and gives it to apps the moment they ask.
            </>
          )}
        </p>
        <p className="mt-2 text-xs text-muted">
          Committed: {f.bytes(m.commitTotal.value)} of a {f.bytes(m.commitLimit.value)} limit (RAM + page file). If commit reaches the limit, apps can fail to get memory even when "used" looks fine.
        </p>
      </div>
    </Panel>
  );
}

function AppTrends({ apps, inUse }: { apps: AppGroup[]; inUse: number | null }) {
  const [hours, setHours] = useState<"1" | "24">("1");
  const q = useQuery({ queryKey: ["app-usage", hours], queryFn: () => invoke<AppUsage>("get_app_usage", { hours: Number(hours) }), enabled: inTauri, refetchInterval: 60_000 });
  const leaks = useQuery({ queryKey: ["leak-watch"], queryFn: () => invoke<LeakWatch>("get_leak_watch"), enabled: inTauri, refetchInterval: 30_000 });
  const leaking = new Set((leaks.data?.flags ?? []).map((l) => l.key));
  const series = new Map((q.data?.apps ?? []).map((a) => [a.appId, a]));
  const top = apps.slice().sort((a, b) => b.privateWs - a.privateWs).slice(0, 12);
  const missing = q.data ? top.filter((g) => (series.get(g.id)?.points.length ?? 0) < 2).length : 0;
  return (
    <Panel
      title="Apps using memory"
      actions={<Select label="Trend" value={hours} onChange={setHours} options={[{ value: "1", label: "Last hour" }, { value: "24", label: "Last 24 hours" }]} className="w-40" />}
    >
      <table className="w-full text-sm">
        <caption className="sr-only">Memory per app with trend</caption>
        <thead className="text-left text-xs text-muted">
          <tr>
            <th className="py-1 font-normal">App</th>
            <th className="py-1 text-right font-normal">Memory</th>
            <th className="py-1 text-right font-normal">Share</th>
            <th className="w-48 py-1 pl-4 font-normal">Trend</th>
            <th className="py-1" />
          </tr>
        </thead>
        <tbody>
          {top.map((g) => {
            const s = series.get(g.id);
            const t0 = s?.points[0]?.[0] ?? 0;
            const leak = g.members.some((k) => leaking.has(k));
            const blocked = blockedReason(g);
            return (
              <tr key={g.id} className="border-t border-border/60">
                <td className="py-1.5 pr-2">
                  <span className="font-medium">{g.name}</span>
                  {g.processCount > 1 && <span className="text-xs text-muted"> ({g.processCount})</span>}
                  {leak && <span className="ml-2 rounded bg-warn/15 px-1.5 text-[11px] text-warn">possible leak</span>}
                </td>
                <td className="num py-1.5 text-right">{f.bytes(g.privateWs)}</td>
                <td className="num py-1.5 text-right text-muted">{inUse ? f.pct((g.privateWs / inUse) * 100, 0) : "—"}</td>
                <td className="py-1.5 pl-4">
                  {s && s.points.length > 1 ? (
                    <LiveChart compact height={28} label={`${g.name} memory trend`} series={[{ key: `mem-${g.id}`, label: "Memory" }]} data={{ t: s.points.map((p) => (p[0] - t0) / 1000), values: [s.points.map((p) => p[1])] }} format={(v) => f.bytes(v)} />
                  ) : (
                    <span className="text-xs text-muted" title="Memory is recorded once a minute; a trend needs two points">—</span>
                  )}
                </td>
                <td className="whitespace-nowrap py-1.5 text-right">
                  {!g.isWindows && g.hasWindow && !blocked && (
                    <>
                      <Button size="sm" variant="ghost" onClick={() => void closeApp(g)}>
                        Close…
                      </Button>
                      {leak && g.roots.length === 1 && (
                        <Button size="sm" variant="ghost" onClick={() => void restartApp(g)}>
                          Restart…
                        </Button>
                      )}
                    </>
                  )}
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
      {missing > 0 && (
        <p className="mt-2 text-xs text-muted">
          Trends fill in as memory is recorded once a minute while the app runs (in the tray too). History is kept for 2 days.
        </p>
      )}
    </Panel>
  );
}

function Helps({ apps, rows }: { apps: AppGroup[]; rows: ProcessSection["processes"]["value"] }) {
  const navigate = useNavigate();
  const b = browserMemory(apps);
  const candidates = useMemo(
    () =>
      (rows ?? [])
        .filter((r) => !r.protectedReason && !r.isWindows && r.privateWs > 50 * 1024 ** 2)
        .sort((a, b) => b.privateWs - a.privateWs)
        .slice(0, 15),
    [rows],
  );
  const [pick, setPick] = useState("");
  const chosen = candidates.find((r) => r.key === pick) ?? candidates[0];
  return (
    <div className="grid gap-4 lg:grid-cols-2">
      <Panel title="What genuinely helps">
        <ul className="space-y-3 text-sm">
          <li className="flex gap-2">
            <XCircle className="mt-0.5 size-4 shrink-0 text-accent" aria-hidden />
            <span>Close or restart an app you aren't using (the table above). This is the only thing that really frees memory.</span>
          </li>
          {b.bytes > 1.5 * 1024 ** 3 && (
            <li className="flex gap-2">
              <Globe className="mt-0.5 size-4 shrink-0 text-accent" aria-hidden />
              <span>
                Your browsers ({b.names.join(", ")}) use <span className="font-semibold">{f.bytes(b.bytes)}</span> across {b.processes} processes. Closing tabs you don't need frees most of it.
              </span>
            </li>
          )}
          <li className="flex gap-2">
            <Rocket className="mt-0.5 size-4 shrink-0 text-accent" aria-hidden />
            <span>
              Stop heavy apps starting with Windows.{" "}
              <button className="text-accent underline" onClick={() => navigate("/performance?section=startup")}>
                Startup programs
              </button>
            </span>
          </li>
          <li className="flex gap-2">
            <Info className="mt-0.5 size-4 shrink-0 text-muted" aria-hidden />
            <span className="text-muted">"RAM booster" apps that make the number go down only push memory to standby or disk; apps then load slower. This page doesn't do that.</span>
          </li>
        </ul>
      </Panel>
      <Panel title="Advanced">
        <div className="space-y-4 text-sm">
          <div>
            <h3 className="font-medium">Trim one app's working set</h3>
            <p className="text-xs text-muted">Moves its pages to standby or the page file with Windows' EmptyWorkingSet. The memory comes back as soon as the app uses it, and the app may stutter while it does.</p>
            {chosen ? (
              <div className="mt-2 flex flex-wrap items-end gap-2">
                <Select label="Process" value={chosen.key} onChange={setPick} options={candidates.map((r) => ({ value: r.key, label: `${r.name} (PID ${r.pid}) — ${f.bytes(r.privateWs)}` }))} className="w-80" />
                <Button
                  icon={<Scissors className="size-4" />}
                  onClick={() => void runAction(() => invoke<Issued>("prepare_trim_working_set", { pid: chosen.pid, createTime: chosen.createTime }), { confirmLabel: "Trim working set" })}
                >
                  Trim…
                </Button>
              </div>
            ) : (
              <p className="mt-2 text-xs text-muted">No app processes over 50 MB right now.</p>
            )}
          </div>
          <div>
            <h3 className="font-medium">Clear the standby list</h3>
            <p className="text-xs text-muted">
              Not done by this app: the only way is an undocumented Windows call. If you really need it (for example before a benchmark), Microsoft's Sysinternals RAMMap does it: Empty → Empty Standby List. Apps load slower afterwards, because the cache is gone.
            </p>
            <Button className="mt-2" size="sm" icon={<ExternalLink className="size-3.5" />} onClick={() => invoke("open_help_link", { id: "rammap" }).catch((e) => toast.error("Can't open the page", errorMessage(e)))}>
              RAMMap (Microsoft)
            </Button>
          </div>
        </div>
      </Panel>
    </div>
  );
}

export default function MemoryPage() {
  useCollectorDemand("processes");
  const mem = useTelemetry((s) => (s.sections as Record<string, unknown>).memory as MemorySection | undefined);
  const proc = useTelemetry((s) => (s.sections as Record<string, unknown>).processes as ProcessSection | undefined);
  const error = useTelemetry((s) => s.errors.memory);
  return (
    <Page>
      <PageHeader title="Memory" description="An honest look at RAM: what is using it, whether your PC is short, and what actually helps." />
      {error && !mem ? (
        <ErrorState message={String(error)} />
      ) : !mem?.pressure ? (
        <LoadingBlock rows={6} label="Reading memory" />
      ) : (
        <div className="space-y-4">
          <PressureCard p={mem.pressure} />
          <Breakdown m={mem} />
          {proc ? <AppTrends apps={proc.apps} inUse={proc.inUse} /> : <LoadingBlock rows={4} label="Grouping apps" />}
          <Helps apps={proc?.apps ?? []} rows={proc?.processes.value ?? []} />
          <p className="text-xs text-muted">
            <Tip label="Sources: GlobalMemoryStatusEx, GetPerformanceInfo, PDH \\Memory\\*, and NtQuerySystemInformation for per-process figures.">
              <span className="underline decoration-dotted">How this is measured</span>
            </Tip>
          </p>
        </div>
      )}
    </Page>
  );
}
