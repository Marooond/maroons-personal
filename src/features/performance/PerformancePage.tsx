import { useEffect, useMemo, useRef, useState } from "react";
import { useSearchParams } from "react-router-dom";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { BatteryMedium, CalendarClock, CheckCircle2, ExternalLink, Plus, RotateCcw, Trash2, XCircle, Zap } from "lucide-react";
import { Page, PageHeader } from "@/components/PageHeader";
import { Bar, Button, Input, Panel, Select, toneFor, cx, Tip } from "@/components/ui";
import { HowMeasured, ReadingValue, StatusChip } from "@/components/Provenance";
import { EmptyState, ErrorState, LoadingBlock } from "@/components/States";
import { LiveChart } from "@/components/LiveChart";
import { useTelemetry } from "@/lib/telemetry";
import { useCollectorDemand } from "@/lib/demand";
import { errorMessage, invoke, inTauri } from "@/lib/ipc";
import { runAction, type Issued } from "@/lib/actions";
import { toast } from "@/lib/toast";
import * as f from "@/lib/format";
import type { ProcessSection } from "@/features/processes/model";

interface Profile {
  id: string;
  name: string;
  builtin: boolean;
  description: string;
  powerScheme: string | null;
  perfMode: "quiet" | "balanced" | "performance" | null;
  polling: "normal" | "saver";
  priorities: { exe: string; priority: string }[];
}
interface Scheme {
  guid: string;
  name: string;
  active: boolean;
}
interface ProfilesView {
  profiles: Profile[];
  active: { profileId: string; profileName: string; appliedAt: number; results: { what: string; ok: boolean; verified: boolean; detail: string }[] } | null;
  schemes: Scheme[];
}
interface StartupItem {
  id: string;
  name: string;
  command: string;
  location: string;
  scope: "user" | "machine";
  enabled: boolean | null;
  impact: string;
  source: string;
  microsoft: boolean;
}

function Live() {
  const s = useTelemetry((x) => x.sections);
  const procs = (s as Record<string, unknown>).processes as ProcessSection | undefined;
  const top = useMemo(() => {
    const rows = procs?.processes.value ?? [];
    return {
      cpu: rows.filter((r) => r.cpu !== null && r.pid !== 0).sort((a, b) => (b.cpu ?? 0) - (a.cpu ?? 0)).slice(0, 5),
      mem: rows.slice().sort((a, b) => b.privateBytes - a.privateBytes).slice(0, 5),
      io: rows.filter((r) => r.ioReadBps !== null).sort((a, b) => (b.ioReadBps ?? 0) + (b.ioWriteBps ?? 0) - ((a.ioReadBps ?? 0) + (a.ioWriteBps ?? 0))).slice(0, 5),
    };
  }, [procs]);
  const m = s.memory;
  return (
    <div className="grid grid-cols-1 gap-4 xl:grid-cols-2">
      <Panel title="CPU" actions={s.cpu && <StatusChip reading={s.cpu.total} />}>
        <LiveChart series={[{ key: "cpu.total", label: "CPU" }]} height={110} yMax={100} format={(v) => f.pct(v)} label="CPU utilisation" />
        <div className="mt-3 grid grid-cols-8 gap-1.5" aria-label="Per-core load">
          {s.cpu?.perCore.value?.map((v, i) => (
            <div key={i} title={`CPU ${i}: ${f.pct(v)}`} className="h-8 rounded-md border border-border" style={{ background: `color-mix(in srgb, var(--mp-accent) ${Math.round(v)}%, transparent)` }}>
              <span className="sr-only">
                CPU {i} {f.pct(v)}
              </span>
            </div>
          ))}
        </div>
        <div className="mt-2 flex justify-between text-xs text-muted">
          <span>Clock {s.cpu?.frequencyMhz.value ? f.mhz(s.cpu.frequencyMhz.value) : "N/A"}</span>
          <span>Queue {s.cpu?.queueLength.value ?? "N/A"}</span>
          <span>{f.num(s.cpu?.contextSwitches.value)} context switches/s</span>
        </div>
      </Panel>
      <Panel title="Memory pressure" actions={<HowMeasured title="Memory pressure" sources={[m?.commitTotal.source ?? "", m?.pagesInput.source ?? ""]} explanation="Commit near its limit or sustained hard faults mean real pressure. A high 'used' figure alone does not: standby is cache Windows gives back instantly." />}>
        <dl className="space-y-2 text-sm">
          {[
            ["In use", m?.inUse, m?.total.value],
            ["Standby (cache)", m?.standby, m?.total.value],
            ["Committed", m?.commitTotal, m?.commitLimit.value],
          ].map(([label, r, max]) => (
            <div key={label as string}>
              <div className="mb-1 flex justify-between text-xs">
                <dt className="text-muted">{label as string}</dt>
                <dd className="num">
                  <ReadingValue reading={r as never} format={(v: number) => `${f.bytes(v)} of ${f.bytes(max as number)}`} />
                </dd>
              </div>
              <Bar value={(r as { value: number | null } | undefined)?.value ?? null} max={(max as number) || 1} tone={label === "Committed" ? toneFor(m?.commitPercent.value, 85, 95) : "accent"} label={label as string} />
            </div>
          ))}
          <div className="flex justify-between pt-1 text-xs">
            <dt className="text-muted">Hard faults (pages read from disk)</dt>
            <dd className="num">{f.num(m?.pagesInput.value)}/s</dd>
          </div>
          <div className="flex justify-between text-xs">
            <dt className="text-muted">All page faults</dt>
            <dd className="num">{f.num(m?.pageFaults.value)}/s</dd>
          </div>
        </dl>
      </Panel>
      <Panel title="GPU engines">
        {(s.gpu?.adapters ?? []).map((g) => (
          <div key={g.luid} className="mb-3">
            <div className="mb-1 text-xs font-semibold">{g.name}</div>
            <div className="grid grid-cols-2 gap-x-4 gap-y-1">
              {Object.entries(g.engines.value ?? {}).map(([k, v]) => (
                <div key={k} className="flex items-center gap-2 text-xs">
                  <span className="w-28 truncate text-muted">{k}</span>
                  <Bar value={v} label={`${g.name} ${k}`} />
                  <span className="num w-10 text-right">{v.toFixed(0)}%</span>
                </div>
              ))}
            </div>
          </div>
        ))}
      </Panel>
      <Panel title="Disks">
        <LiveChart series={[{ key: "disk.read", label: "Read", color: "--mp-ok" }, { key: "disk.write", label: "Write", color: "--mp-blue" }]} height={90} format={f.rate} label="Disk throughput" />
        {(s.disk?.disks.value ?? []).map((d) => (
          <div key={d.instance} className="mt-2 flex justify-between text-xs">
            <span>Disk {d.instance}</span>
            <span className="num text-muted">
              active {d.activePercent.toFixed(0)}% · queue {d.queue.toFixed(0)} · {d.latencyMs.toFixed(1)} ms
            </span>
          </div>
        ))}
      </Panel>
      <Panel title="Top resource consumers" className="xl:col-span-2" actions={procs && <StatusChip reading={procs.processes} />}>
        <div className="grid grid-cols-3 gap-6 text-xs">
          {(
            [
              ["CPU", top.cpu, (r: (typeof top.cpu)[number]) => f.pct(r.cpu, 1)],
              ["Private memory", top.mem, (r: (typeof top.cpu)[number]) => f.bytes(r.privateBytes)],
              ["I/O (all devices)", top.io, (r: (typeof top.cpu)[number]) => f.rate((r.ioReadBps ?? 0) + (r.ioWriteBps ?? 0))],
            ] as const
          ).map(([title, list, fmt]) => (
            <div key={title}>
              <div className="mb-1 font-semibold text-muted">{title}</div>
              <ol className="space-y-1">
                {list.map((r) => (
                  <li key={r.key} className="flex justify-between gap-2">
                    <span className="truncate">{r.name}</span>
                    <span className="num">{fmt(r)}</span>
                  </li>
                ))}
                {list.length === 0 && <li className="text-muted">Collecting…</li>}
              </ol>
            </div>
          ))}
        </div>
      </Panel>
    </div>
  );
}

function ProfileEditor({ schemes, onSaved }: { schemes: Scheme[]; onSaved: () => void }) {
  const [name, setName] = useState("");
  const [scheme, setScheme] = useState<string>("");
  const [mode, setMode] = useState<string>("");
  const [polling, setPolling] = useState<"normal" | "saver">("normal");
  const [rules, setRules] = useState<{ exe: string; priority: string }[]>([]);
  const save = async () => {
    try {
      await invoke("save_profile", { profile: { id: "", name, builtin: false, description: "Custom profile", powerScheme: scheme || null, perfMode: mode || null, polling, priorities: rules.filter((r) => r.exe.trim()) } });
      toast.success(`Saved profile “${name}”`);
      setName("");
      setRules([]);
      onSaved();
    } catch (e) {
      toast.error("Profile not saved", errorMessage(e));
    }
  };
  return (
    <div className="mt-4 rounded-xl border border-border bg-panel-2 p-3">
      <div className="mb-2 text-xs font-semibold text-muted">New custom profile</div>
      <div className="flex flex-wrap items-end gap-2">
        <Input label="Name" value={name} onChange={(e) => setName(e.target.value)} className="w-44" />
        <Select label="Power plan" value={scheme} onChange={setScheme} options={[{ value: "", label: "Leave unchanged" }, ...schemes.map((s) => ({ value: s.guid, label: s.name }))]} className="w-44" />
        <Select
          label="Performance mode"
          value={mode}
          onChange={setMode}
          options={[{ value: "", label: "Leave unchanged" }, { value: "quiet", label: "Quiet" }, { value: "balanced", label: "Balanced" }, { value: "performance", label: "Performance" }]}
          className="w-44"
        />
        <Select label="App monitoring" value={polling} onChange={setPolling} options={[{ value: "normal", label: "Normal" }, { value: "saver", label: "Battery saver" }]} className="w-40" />
      </div>
      <div className="mt-2 space-y-2">
        {rules.map((r, i) => (
          <div key={i} className="flex items-end gap-2">
            <Input label="Program (exe name)" placeholder="obs64.exe" value={r.exe} onChange={(e) => setRules((x) => x.map((y, j) => (j === i ? { ...y, exe: e.target.value } : y)))} className="w-44" />
            <Select
              label="Priority"
              value={r.priority}
              onChange={(v) => setRules((x) => x.map((y, j) => (j === i ? { ...y, priority: v } : y)))}
              options={[
                { value: "below_normal", label: "Below normal" },
                { value: "normal", label: "Normal" },
                { value: "above_normal", label: "Above normal" },
                { value: "high", label: "High" },
              ]}
              className="w-40"
            />
            <Button size="sm" variant="ghost" aria-label="Remove rule" onClick={() => setRules((x) => x.filter((_, j) => j !== i))} icon={<Trash2 className="size-3.5" />} />
          </div>
        ))}
        <div className="flex gap-2">
          <Button size="sm" variant="ghost" onClick={() => setRules((x) => [...x, { exe: "", priority: "above_normal" }])} icon={<Plus className="size-3.5" />}>
            Add process priority
          </Button>
          <div className="flex-1" />
          <Button size="sm" variant="primary" disabled={!name.trim()} onClick={save}>
            Save profile
          </Button>
        </div>
      </div>
    </div>
  );
}

function Profiles() {
  const qc = useQueryClient();
  const q = useQuery({ queryKey: ["profiles"], queryFn: () => invoke<ProfilesView>("list_profiles"), enabled: inTauri });
  const [creating, setCreating] = useState(false);
  if (q.isLoading) return <LoadingBlock rows={4} />;
  if (q.error) return <ErrorState message={errorMessage(q.error)} onRetry={() => q.refetch()} />;
  const v = q.data!;
  const refresh = () => qc.invalidateQueries({ queryKey: ["profiles"] });
  const apply = async (p: Profile) => {
    await runAction(() => invoke<Issued>("prepare_apply_profile", { id: p.id }), { confirmLabel: `Apply ${p.name}` });
    refresh();
  };
  const revert = async () => {
    await runAction(() => invoke<Issued>("prepare_revert_profile"), { confirmLabel: "Revert" });
    refresh();
  };
  return (
    <Panel
      title="Profiles"
      actions={
        <Button size="sm" variant="ghost" onClick={() => invoke("open_settings_page", { page: "ms-settings:powersleep" })} icon={<ExternalLink className="size-3.5" />}>
          Open power settings
        </Button>
      }
    >
      <p className="mb-3 text-xs text-muted">
        A profile only switches the performance mode (see Performance modes), the Windows power plan, this app's own monitoring rate, and the priority of programs you choose. Power plans on this PC: {v.schemes.map((s) => s.name).join(", ") || "none found"}.
        Everything is put back when you revert or quit the app. Give a game a profile in the Game Centre to switch it automatically while you play.
      </p>
      {v.active && (
        <div className="mb-3 rounded-xl border border-accent/40 bg-accent/5 p-3 text-xs">
          <div className="mb-1 flex items-center justify-between">
            <span>
              <span className="font-semibold">{v.active.profileName}</span> applied {f.ago(v.active.appliedAt)}
            </span>
            <Button size="sm" onClick={revert} icon={<RotateCcw className="size-3.5" />}>
              Revert
            </Button>
          </div>
          <ul className="space-y-0.5">
            {v.active.results.map((r, i) => (
              <li key={i} className="flex items-center gap-1.5">
                {r.verified ? <CheckCircle2 className="size-3.5 text-ok" aria-label="Verified" /> : <XCircle className="size-3.5 text-crit" aria-label="Not verified" />}
                {r.what}: <span className="text-muted">{r.detail}</span>
              </li>
            ))}
            {v.active.results.length === 0 && <li className="text-muted">Nothing needed changing.</li>}
          </ul>
        </div>
      )}
      <div className="grid grid-cols-1 gap-2 md:grid-cols-3">
        {v.profiles.map((p) => {
          const planAvailable = !p.powerScheme || v.schemes.some((s) => s.guid === p.powerScheme);
          const Icon = p.id === "quiet" ? BatteryMedium : p.id === "performance" ? Zap : CalendarClock;
          return (
            <div key={p.id} className={cx("rounded-xl border p-3", v.active?.profileId === p.id ? "border-accent" : "border-border")}>
              <div className="mb-1 flex items-center gap-2 text-sm font-semibold">
                <Icon className="size-4 text-accent" aria-hidden />
                {p.name}
                {v.active?.profileId === p.id && <span className="rounded-full bg-accent/15 px-2 text-[10px] text-accent">ACTIVE</span>}
              </div>
              <p className="mb-2 text-xs text-muted">{p.description}</p>
              {!planAvailable && <p className="mb-2 text-[11px] text-warn">Its power plan is not on this PC; only the other parts apply.</p>}
              <div className="flex gap-2">
                <Button size="sm" variant="primary" onClick={() => apply(p)}>
                  Preview & apply
                </Button>
                {!p.builtin && (
                  <Button
                    size="sm"
                    variant="ghost"
                    aria-label={`Delete ${p.name}`}
                    onClick={() =>
                      invoke("delete_profile", { id: p.id })
                        .then(refresh)
                        .catch((e) => toast.error("Not deleted", errorMessage(e)))
                    }
                    icon={<Trash2 className="size-3.5" />}
                  />
                )}
              </div>
            </div>
          );
        })}
      </div>
      {creating ? (
        <ProfileEditor schemes={v.schemes} onSaved={() => (setCreating(false), refresh())} />
      ) : (
        <Button size="sm" className="mt-3" onClick={() => setCreating(true)} icon={<Plus className="size-3.5" />}>
          New profile
        </Button>
      )}
    </Panel>
  );
}

function Startup() {
  const q = useQuery({ queryKey: ["startup"], queryFn: () => invoke<StartupItem[]>("get_startup_items"), enabled: inTauri, staleTime: 60_000 });
  const [showMs, setShowMs] = useState(false);
  const items = (q.data ?? []).filter((i) => showMs || !i.microsoft);
  const ref = useRef<HTMLElement>(null);
  const [params] = useSearchParams();
  // Other pages (Memory) link straight to this panel with ?section=startup.
  useEffect(() => {
    if (params.get("section") === "startup") ref.current?.scrollIntoView({ block: "start" });
  }, [params, q.isSuccess]);
  return (
    <Panel
      ref={ref}
      id="startup"
      title="Startup programs"
      actions={
        <>
          <Button size="sm" variant="ghost" onClick={() => invoke("open_settings_page", { page: "ms-settings:startupapps" })} icon={<ExternalLink className="size-3.5" />}>
            Change in Windows Settings
          </Button>
          <Button size="sm" variant="ghost" onClick={() => invoke("open_windows_tool", { id: "taskschd" })} icon={<ExternalLink className="size-3.5" />}>
            Task Scheduler
          </Button>
        </>
      }
    >
      <p className="mb-2 text-xs text-muted">
        Read from the Run registry keys, Startup folders and at-logon scheduled tasks; on/off comes from the same StartupApproved keys Windows uses. Startup impact is shown as “Not measured”: Windows measures it with
        boot tracing this app does not run. Changes are made in Windows Settings (no undocumented registry edits here).
      </p>
      <label className="mb-2 flex items-center gap-2 text-xs text-muted">
        <input type="checkbox" checked={showMs} onChange={(e) => setShowMs(e.target.checked)} /> Show Windows / Microsoft entries ({(q.data ?? []).filter((i) => i.microsoft).length})
      </label>
      {q.isLoading ? (
        <LoadingBlock rows={6} label="Reading startup programs" />
      ) : q.error ? (
        <ErrorState message={errorMessage(q.error)} onRetry={() => q.refetch()} />
      ) : items.length === 0 ? (
        <EmptyState title="No startup programs" />
      ) : (
        <table className="w-full text-xs">
          <thead className="text-left text-muted">
            <tr>
              <th className="py-1 font-normal">Name</th>
              <th className="font-normal">Status</th>
              <th className="font-normal">Impact</th>
              <th className="font-normal">Where</th>
              <th className="font-normal">Command</th>
            </tr>
          </thead>
          <tbody>
            {items.map((i) => (
              <tr key={i.id} className="border-t border-border/60 align-top">
                <td className="py-1.5 pr-2 font-medium">{i.name}</td>
                <td className="pr-2">
                  {i.enabled === null ? (
                    <span className="text-muted">Unknown</span>
                  ) : i.enabled ? (
                    <span className="inline-flex items-center gap-1 text-ok">
                      <CheckCircle2 className="size-3" aria-hidden />
                      Enabled
                    </span>
                  ) : (
                    <span className="inline-flex items-center gap-1 text-muted">
                      <XCircle className="size-3" aria-hidden />
                      Disabled
                    </span>
                  )}
                </td>
                <td className="pr-2 text-muted">
                  <Tip label="This app does not measure startup impact">
                    <span tabIndex={0}>{i.impact}</span>
                  </Tip>
                </td>
                <td className="pr-2 text-muted">
                  {i.location}
                  {i.scope === "machine" && <span className="ml-1 text-[10px]">(all users)</span>}
                </td>
                <td className="selectable max-w-[380px] truncate text-muted" title={i.command}>
                  {i.command}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </Panel>
  );
}

export default function PerformancePage() {
  useCollectorDemand("processes");
  return (
    <Page>
      <PageHeader title="Performance" description="Why is it slow? Live pressure on CPU, memory, GPU and disks, what starts with Windows, and safe profiles." />
      <div className="space-y-4">
        <Live />
        <Profiles />
        <Startup />
      </div>
    </Page>
  );
}
