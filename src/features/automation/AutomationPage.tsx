import { useState } from "react";
import { useSearchParams } from "react-router-dom";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { AlertTriangle, BellOff, CheckCircle2, Eye, Pause, Play, Plus, RotateCcw, Save, Trash2, XCircle } from "lucide-react";
import { Page, PageHeader } from "@/components/PageHeader";
import { Button, Input, Panel, Select, TabPanel, Tabs, Toggle, cx } from "@/components/ui";
import { EmptyState, ErrorState, LoadingBlock } from "@/components/States";
import { errorMessage, invoke, inTauri } from "@/lib/ipc";
import { runAction, type Issued } from "@/lib/actions";
import { toast } from "@/lib/toast";
import type { AppInfo } from "@/lib/types";
import * as f from "@/lib/format";
import { describeAction, describeTrigger, METRICS, type ActionSpec, type AlertRule, type Condition, type Pending, type Rule, type RuleRow, type Run, type Trigger } from "./types";

const TRIGGERS: { value: Trigger["type"]; label: string }[] = [
  { value: "schedule", label: "On a schedule" },
  { value: "interval", label: "Every N minutes" },
  { value: "app_start", label: "When the app starts" },
  { value: "process_started", label: "When a program starts" },
  { value: "process_stopped", label: "When a program stops" },
  { value: "folder_changed", label: "When a folder changes" },
  { value: "metric", label: "When a metric crosses a value" },
  { value: "battery_below", label: "When battery drops below" },
  { value: "network_connected", label: "When the network connects" },
  { value: "network_disconnected", label: "When the network disconnects" },
  { value: "alert_fired", label: "When an alert fires" },
  { value: "manual", label: "Only when I run it" },
];

function defaultTrigger(t: Trigger["type"], home: string): Trigger {
  switch (t) {
    case "schedule":
      return { type: "schedule", cron: "0 18 * * *" };
    case "interval":
      return { type: "interval", minutes: 60 };
    case "process_started":
    case "process_stopped":
      return { type: t, name: "steam.exe" };
    case "folder_changed":
      return { type: "folder_changed", path: `${home}\\Downloads` };
    case "metric":
      return { type: "metric", key: "cpu.total", op: "above", value: 90, for_secs: 60 };
    case "battery_below":
      return { type: "battery_below", percent: 20 };
    case "alert_fired":
      return { type: "alert_fired", alert_id: null };
    default:
      return { type: t } as Trigger;
  }
}

const ACTIONS: { value: ActionSpec["type"]; label: string }[] = [
  { value: "notify", label: "Show a notification" },
  { value: "launch_url", label: "Open a link" },
  { value: "launch_app", label: "Start a program" },
  { value: "switch_profile", label: "Switch profile" },
  { value: "organize_files", label: "Organise files (move/copy)" },
  { value: "end_process", label: "End a program (always asks you)" },
  { value: "log", label: "Write a log entry" },
  { value: "generate_report", label: "Generate a report (PDF)" },
];

function defaultAction(t: ActionSpec["type"], home: string): ActionSpec {
  switch (t) {
    case "notify":
      return { type: "notify", title: "Reminder", body: "" };
    case "launch_url":
      return { type: "launch_url", url: "https://" };
    case "launch_app":
      return { type: "launch_app", path: "", args: "" };
    case "switch_profile":
      return { type: "switch_profile", profile_id: "balanced" };
    case "organize_files":
      return { type: "organize_files", folder: `${home}\\Downloads`, by: "type", mode: "move", pattern: "", target: "", minAgeHours: 0 };
    case "end_process":
      return { type: "end_process", name: "" };
    case "log":
      return { type: "log", message: "" };
    default:
      return { type: "generate_report", kind: "health" };
  }
}

const TEMPLATES = (home: string): { name: string; rule: Rule }[] => [
  {
    name: "Downloads → sort by type",
    rule: { id: "", name: "Sort Downloads by type", enabled: true, trigger: { type: "folder_changed", path: `${home}\\Downloads` }, conditions: [], actions: [defaultAction("organize_files", home)], maxRunsPerHour: 12 },
  },
  {
    name: "Quiet profile on low battery",
    rule: {
      id: "",
      name: "Quiet profile below 20% battery",
      enabled: true,
      trigger: { type: "battery_below", percent: 20 },
      conditions: [],
      actions: [{ type: "switch_profile", profile_id: "quiet" }, { type: "notify", title: "Battery low", body: "Switched to the Quiet profile." }],
      maxRunsPerHour: 2,
    },
  },
  {
    name: "Tell me when the GPU runs hot",
    rule: { id: "", name: "GPU hot reminder", enabled: true, trigger: { type: "metric", key: "gpu.maxTemp", op: "above", value: 85, for_secs: 30 }, conditions: [], actions: [{ type: "notify", title: "GPU is hot", body: "Check airflow or lower game settings." }], maxRunsPerHour: 4 },
  },
];

function TriggerEditor({ t, onChange, home }: { t: Trigger; onChange: (t: Trigger) => void; home: string }) {
  const [simple, setSimple] = useState({ time: "18:00", days: [] as number[] });
  return (
    <div className="flex flex-wrap items-end gap-2">
      <Select label="When" value={t.type} onChange={(v) => onChange(defaultTrigger(v, home))} options={TRIGGERS} className="w-64" />
      {t.type === "schedule" && (
        <>
          <Input label="Time" type="time" value={simple.time} onChange={(e) => {
            const [h, m] = e.target.value.split(":").map(Number);
            setSimple((s) => ({ ...s, time: e.target.value }));
            onChange({ type: "schedule", cron: `${m ?? 0} ${h ?? 0} * * ${simple.days.length ? simple.days.join(",") : "*"}` });
          }} className="w-28" />
          <fieldset className="flex items-center gap-1 text-xs">
            <legend className="sr-only">Days</legend>
            {["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"].map((d, i) => (
              <label key={d} className="flex items-center gap-0.5">
                <input
                  type="checkbox"
                  checked={simple.days.includes(i)}
                  onChange={(e) => {
                    const days = e.target.checked ? [...simple.days, i].sort() : simple.days.filter((x) => x !== i);
                    setSimple((s) => ({ ...s, days }));
                    const [h, m] = simple.time.split(":").map(Number);
                    onChange({ type: "schedule", cron: `${m ?? 0} ${h ?? 0} * * ${days.length ? days.join(",") : "*"}` });
                  }}
                />
                {d}
              </label>
            ))}
          </fieldset>
          <Input label="Cron (advanced)" value={t.cron} onChange={(e) => onChange({ ...t, cron: e.target.value })} className="w-40" />
        </>
      )}
      {t.type === "interval" && <Input label="Minutes" type="number" min={1} value={t.minutes} onChange={(e) => onChange({ ...t, minutes: Number(e.target.value) })} className="w-24" />}
      {(t.type === "process_started" || t.type === "process_stopped") && <Input label="Program (e.g. steam.exe)" value={t.name} onChange={(e) => onChange({ ...t, name: e.target.value })} className="w-48" />}
      {t.type === "folder_changed" && (
        <>
          <Input label="Folder" value={t.path} onChange={(e) => onChange({ ...t, path: e.target.value })} className="w-80" />
          <Button onClick={async () => { const d = await openDialog({ directory: true }); if (typeof d === "string") onChange({ ...t, path: d }); }}>Browse…</Button>
        </>
      )}
      {t.type === "metric" && (
        <>
          <Select label="Metric" value={t.key} onChange={(v) => onChange({ ...t, key: v })} options={METRICS.map((m) => ({ value: m.key, label: m.label }))} className="w-44" />
          <Select label="Is" value={t.op} onChange={(v) => onChange({ ...t, op: v })} options={[{ value: "above", label: "above" }, { value: "below", label: "below" }]} className="w-24" />
          <Input label="Value" type="number" value={t.value} onChange={(e) => onChange({ ...t, value: Number(e.target.value) })} className="w-24" />
          <Input label="For (seconds)" type="number" min={0} value={t.for_secs} onChange={(e) => onChange({ ...t, for_secs: Number(e.target.value) })} className="w-28" />
        </>
      )}
      {t.type === "battery_below" && <Input label="Percent" type="number" value={t.percent} onChange={(e) => onChange({ ...t, percent: Number(e.target.value) })} className="w-24" />}
    </div>
  );
}

function ConditionEditor({ c, onChange, onRemove }: { c: Condition; onChange: (c: Condition) => void; onRemove: () => void }) {
  return (
    <div className="flex flex-wrap items-end gap-2">
      <Select
        label="If"
        value={c.type}
        onChange={(v) => onChange(v === "time_window" ? { type: v, start: "09:00", end: "17:00" } : v === "process_running" ? { type: v, name: "" } : v === "metric" ? { type: v, key: "cpu.total", op: "above", value: 50 } : v === "days_of_week" ? { type: v, days: [0, 1, 2, 3, 4] } : ({ type: v } as Condition))}
        options={[
          { value: "time_window", label: "Time is between" },
          { value: "on_ac", label: "Plugged in" },
          { value: "on_battery", label: "On battery" },
          { value: "process_running", label: "A program is running" },
          { value: "metric", label: "A metric is above/below" },
          { value: "days_of_week", label: "Day of week is" },
        ]}
        className="w-52"
      />
      {c.type === "time_window" && (
        <>
          <Input label="From" type="time" value={c.start} onChange={(e) => onChange({ ...c, start: e.target.value })} className="w-28" />
          <Input label="To" type="time" value={c.end} onChange={(e) => onChange({ ...c, end: e.target.value })} className="w-28" />
        </>
      )}
      {c.type === "process_running" && <Input label="Program" value={c.name} onChange={(e) => onChange({ ...c, name: e.target.value })} className="w-44" />}
      {c.type === "metric" && (
        <>
          <Select label="Metric" value={c.key} onChange={(v) => onChange({ ...c, key: v })} options={METRICS.map((m) => ({ value: m.key, label: m.label }))} className="w-44" />
          <Select label="Is" value={c.op} onChange={(v) => onChange({ ...c, op: v })} options={[{ value: "above", label: "above" }, { value: "below", label: "below" }]} className="w-24" />
          <Input label="Value" type="number" value={c.value} onChange={(e) => onChange({ ...c, value: Number(e.target.value) })} className="w-24" />
        </>
      )}
      {c.type === "days_of_week" && (
        <fieldset className="flex items-center gap-1 text-xs">
          {["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"].map((d, i) => (
            <label key={d} className="flex items-center gap-0.5">
              <input type="checkbox" checked={c.days.includes(i)} onChange={(e) => onChange({ ...c, days: e.target.checked ? [...c.days, i] : c.days.filter((x) => x !== i) })} />
              {d}
            </label>
          ))}
        </fieldset>
      )}
      <Button size="sm" variant="ghost" aria-label="Remove condition" onClick={onRemove} icon={<Trash2 className="size-3.5" />} />
    </div>
  );
}

function ActionEditor({ a, onChange, onRemove, profiles }: { a: ActionSpec; onChange: (a: ActionSpec) => void; onRemove: () => void; profiles: { id: string; name: string }[] }) {
  return (
    <div className="flex flex-wrap items-end gap-2 rounded-xl border border-border p-2">
      <Select label="Then" value={a.type} onChange={(v) => onChange(defaultAction(v, a.type === "organize_files" ? a.folder.replace(/\\Downloads$/, "") : ""))} options={ACTIONS} className="w-56" />
      {a.type === "notify" && (
        <>
          <Input label="Title" value={a.title} onChange={(e) => onChange({ ...a, title: e.target.value })} className="w-48" />
          <Input label="Message" value={a.body} onChange={(e) => onChange({ ...a, body: e.target.value })} className="w-72" />
        </>
      )}
      {a.type === "launch_url" && <Input label="Link (https://)" value={a.url} onChange={(e) => onChange({ ...a, url: e.target.value })} className="w-80" />}
      {a.type === "launch_app" && (
        <>
          <Input label="Program" value={a.path} onChange={(e) => onChange({ ...a, path: e.target.value })} className="w-80" />
          <Button onClick={async () => { const p = await openDialog({ filters: [{ name: "Programs", extensions: ["exe"] }] }); if (typeof p === "string") onChange({ ...a, path: p }); }}>Browse…</Button>
          <Input label="Arguments" value={a.args} onChange={(e) => onChange({ ...a, args: e.target.value })} className="w-40" />
        </>
      )}
      {a.type === "switch_profile" && <Select label="Profile" value={a.profile_id} onChange={(v) => onChange({ ...a, profile_id: v })} options={profiles.map((p) => ({ value: p.id, label: p.name }))} className="w-44" />}
      {a.type === "organize_files" && (
        <>
          <Input label="Folder" value={a.folder} onChange={(e) => onChange({ ...a, folder: e.target.value })} className="w-72" />
          <Select label="Sort" value={a.by} onChange={(v) => onChange({ ...a, by: v })} options={[{ value: "type", label: "By file type" }, { value: "month", label: "By month" }, { value: "pattern", label: "Matching a pattern" }]} className="w-40" />
          {a.by === "pattern" && (
            <>
              <Input label="Pattern" placeholder="*.pdf" value={a.pattern} onChange={(e) => onChange({ ...a, pattern: e.target.value })} className="w-28" />
              <Input label="Into sub-folder" value={a.target} onChange={(e) => onChange({ ...a, target: e.target.value })} className="w-32" />
            </>
          )}
          <Select label="Mode" value={a.mode} onChange={(v) => onChange({ ...a, mode: v })} options={[{ value: "move", label: "Move" }, { value: "copy", label: "Copy" }]} className="w-24" />
          <Input label="Skip files newer than (h)" type="number" min={0} value={a.minAgeHours} onChange={(e) => onChange({ ...a, minAgeHours: Number(e.target.value) })} className="w-40" />
        </>
      )}
      {a.type === "end_process" && <Input label="Program (asks you each time)" value={a.name} onChange={(e) => onChange({ ...a, name: e.target.value })} className="w-56" />}
      {a.type === "log" && <Input label="Message" value={a.message} onChange={(e) => onChange({ ...a, message: e.target.value })} className="w-80" />}
      {a.type === "generate_report" && (
        <Select
          label="Report (last 7 days, saved to Documents\Maroon's Personal Reports)"
          value={a.kind}
          onChange={(v) => onChange({ ...a, kind: v })}
          options={[
            { value: "health", label: "System health" },
            { value: "performance", label: "Performance" },
            { value: "storage", label: "Storage" },
            { value: "network", label: "Network usage" },
            { value: "games", label: "Game sessions" },
            { value: "automation", label: "Automation history" },
            { value: "hardware", label: "Hardware summary" },
          ]}
          className="w-80"
        />
      )}
      <Button size="sm" variant="ghost" aria-label="Remove action" onClick={onRemove} icon={<Trash2 className="size-3.5" />} />
    </div>
  );
}

function Builder({ initial, home, onDone }: { initial: Rule; home: string; onDone: () => void }) {
  const [r, setR] = useState<Rule>(initial);
  const [preview, setPreview] = useState<{ folder: string; mode: string; plan: { from: string; to: string; size: number }[] }[] | null>(null);
  const profiles = useQuery({ queryKey: ["profiles"], queryFn: () => invoke<{ profiles: { id: string; name: string }[] }>("list_profiles"), enabled: inTauri });
  const save = async () => {
    try {
      await invoke("save_rule", { rule: r });
      toast.success("Rule saved", r.actions.some((a) => a.type === "organize_files") ? "It will dry-run until you approve its first real run." : undefined);
      onDone();
    } catch (e) {
      toast.error("Not saved", errorMessage(e));
    }
  };
  const dry = async () => {
    try {
      setPreview(await invoke("preview_rule", { rule: r }));
    } catch (e) {
      toast.error("Preview failed", errorMessage(e));
    }
  };
  return (
    <Panel title={initial.id ? `Edit “${initial.name}”` : "New rule"}>
      <div className="space-y-4">
        <Input label="Name" value={r.name} onChange={(e) => setR({ ...r, name: e.target.value })} className="w-96" />
        <TriggerEditor t={r.trigger} onChange={(t) => setR({ ...r, trigger: t })} home={home} />
        <div className="space-y-2">
          {r.conditions.map((c, i) => (
            <ConditionEditor key={i} c={c} onChange={(c2) => setR({ ...r, conditions: r.conditions.map((x, j) => (j === i ? c2 : x)) })} onRemove={() => setR({ ...r, conditions: r.conditions.filter((_, j) => j !== i) })} />
          ))}
          <Button size="sm" variant="ghost" onClick={() => setR({ ...r, conditions: [...r.conditions, { type: "on_ac" }] })} icon={<Plus className="size-3.5" />}>
            Add condition
          </Button>
        </div>
        <div className="space-y-2">
          {r.actions.map((a, i) => (
            <ActionEditor key={i} a={a} profiles={profiles.data?.profiles ?? []} onChange={(a2) => setR({ ...r, actions: r.actions.map((x, j) => (j === i ? a2 : x)) })} onRemove={() => setR({ ...r, actions: r.actions.filter((_, j) => j !== i) })} />
          ))}
          <div className="flex gap-2">
            <Button size="sm" variant="ghost" onClick={() => setR({ ...r, actions: [...r.actions, defaultAction("notify", home)] })} icon={<Plus className="size-3.5" />}>
              Add action
            </Button>
          </div>
        </div>
        <Input label="At most this many runs per hour" type="number" min={1} max={120} value={r.maxRunsPerHour} onChange={(e) => setR({ ...r, maxRunsPerHour: Number(e.target.value) })} className="w-56" />
        <div className="flex gap-2">
          <Button variant="primary" onClick={save} icon={<Save className="size-4" />}>
            Save rule
          </Button>
          {r.actions.some((a) => a.type === "organize_files") && (
            <Button onClick={dry} icon={<Eye className="size-4" />}>
              Preview (dry run)
            </Button>
          )}
          <Button variant="ghost" onClick={onDone}>
            Cancel
          </Button>
        </div>
        {preview && (
          <div className="rounded-xl border border-border bg-panel-2 p-3 text-xs">
            {preview.map((p) => (
              <div key={p.folder}>
                <div className="mb-1 font-semibold">
                  Dry run in {p.folder}: {p.plan.length} file(s) would be {p.mode === "move" ? "moved" : "copied"}. Nothing was changed.
                </div>
                <ul className="max-h-48 overflow-y-auto">
                  {p.plan.map((x) => (
                    <li key={x.from} className="selectable truncate">
                      {x.from.split("\\").pop()} → {x.to.split("\\").slice(-2).join("\\")}
                    </li>
                  ))}
                </ul>
              </div>
            ))}
          </div>
        )}
      </div>
    </Panel>
  );
}

function Rules({ home }: { home: string }) {
  const qc = useQueryClient();
  const q = useQuery({ queryKey: ["rules"], queryFn: () => invoke<{ rules: RuleRow[]; paused: boolean; pending: Pending[] }>("list_rules"), enabled: inTauri, refetchInterval: 5000 });
  const [editing, setEditing] = useState<Rule | null>(null);
  const refresh = () => qc.invalidateQueries({ queryKey: ["rules"] });
  if (q.isLoading) return <LoadingBlock rows={4} />;
  if (q.error) return <ErrorState message={errorMessage(q.error)} onRetry={() => q.refetch()} />;
  const d = q.data!;
  if (editing) return <Builder initial={editing} home={home} onDone={() => (setEditing(null), refresh())} />;
  const approve = (id: string) => runAction(() => invoke<Issued>("prepare_approve_rule", { id }), { confirmLabel: "Approve and run" }).then(refresh);
  return (
    <div className="space-y-4">
      <Panel>
        <div className="flex flex-wrap items-center gap-3">
          <Toggle
            label="Pause all automations (kill switch)"
            description="Rules run while the app is open or in the tray. To keep them running after a restart, turn on Launch at login."
            checked={d.paused}
            onChange={(v) => invoke("set_automations_paused", { paused: v }).then(refresh)}
          />
          <div className="flex-1" />
          <Select
            label="Start from a template"
            value=""
            onChange={(v) => {
              const t = TEMPLATES(home).find((x) => x.name === v);
              if (t) setEditing(structuredClone(t.rule));
            }}
            options={[{ value: "", label: "Choose…" }, ...TEMPLATES(home).map((t) => ({ value: t.name, label: t.name }))]}
            className="w-64"
          />
          <Button variant="primary" className="self-end" onClick={() => setEditing({ id: "", name: "", enabled: true, trigger: { type: "manual" }, conditions: [], actions: [defaultAction("notify", home)], maxRunsPerHour: 12 })} icon={<Plus className="size-4" />}>
            New rule
          </Button>
        </div>
      </Panel>
      {d.pending.length > 0 && (
        <Panel title="Waiting for you">
          <ul className="space-y-2">
            {d.pending.map((p) => (
              <li key={p.id} className="flex flex-wrap items-center gap-3 rounded-xl border border-warn/40 bg-warn/5 p-3 text-sm">
                <AlertTriangle className="size-4 text-warn" aria-hidden />
                <span className="flex-1">{p.message}</span>
                {p.kind === "approve_files" ? (
                  <Button size="sm" variant="primary" onClick={() => approve(p.ruleId)}>
                    Review and approve
                  </Button>
                ) : (
                  <Button size="sm" variant="danger" onClick={() => toast.info("Open Processes, find the program, and end it there", "Ending a program is always your decision.")}>
                    Review
                  </Button>
                )}
                <Button size="sm" variant="ghost" onClick={() => invoke("dismiss_pending", { id: p.id }).then(refresh)}>
                  Dismiss
                </Button>
              </li>
            ))}
          </ul>
        </Panel>
      )}
      {d.rules.length === 0 ? (
        <EmptyState title="No rules yet" body="Start from a template like “Downloads → sort by type”, or create your own." />
      ) : (
        d.rules.map((r) => (
          <Panel key={r.id}>
            <div className="flex flex-wrap items-start gap-3">
              <div className="min-w-0 flex-1">
                <div className="flex items-center gap-2">
                  <span className="font-semibold">{r.name}</span>
                  {!r.enabled && <span className="rounded-full bg-hover px-2 text-[10px] text-muted">PAUSED</span>}
                  {r.needsApproval && <span className="rounded-full bg-warn/15 px-2 text-[10px] text-warn">DRY RUN UNTIL APPROVED</span>}
                </div>
                <div className="text-xs text-muted">
                  {describeTrigger(r.trigger)}
                  {r.conditions.length > 0 && ` · if ${r.conditions.length} condition(s)`} · then {r.actions.map(describeAction).join(", ")}
                </div>
                {r.pausedReason && <div className="mt-1 text-xs text-crit">{r.pausedReason}</div>}
                {r.lastRun && (
                  <div className="mt-1 flex items-center gap-1 text-xs text-muted">
                    {r.lastRun.ok ? <CheckCircle2 className="size-3 text-ok" aria-hidden /> : <XCircle className="size-3 text-crit" aria-hidden />}
                    Last run {f.ago(r.lastRun.startedAt)}: {r.lastRun.result}
                  </div>
                )}
              </div>
              <div className="flex flex-wrap gap-1">
                {r.needsApproval && (
                  <Button size="sm" variant="primary" onClick={() => approve(r.id)}>
                    Review & approve
                  </Button>
                )}
                <Button size="sm" onClick={() => invoke("run_rule_now", { id: r.id }).then(() => (toast.success(`Ran “${r.name}”`), refresh())).catch((e) => toast.error("Run failed", errorMessage(e)))} icon={<Play className="size-3.5" />}>
                  Run now
                </Button>
                <Button size="sm" onClick={() => invoke("set_rule_enabled", { id: r.id, enabled: !r.enabled || !!r.pausedReason }).then(refresh)} icon={r.enabled && !r.pausedReason ? <Pause className="size-3.5" /> : <Play className="size-3.5" />}>
                  {r.enabled && !r.pausedReason ? "Pause" : "Resume"}
                </Button>
                <Button size="sm" variant="ghost" onClick={() => setEditing(r)}>
                  Edit
                </Button>
                <Button size="sm" variant="ghost" aria-label={`Delete ${r.name}`} onClick={() => invoke("delete_rule", { id: r.id }).then(refresh)} icon={<Trash2 className="size-3.5" />} />
              </div>
            </div>
          </Panel>
        ))
      )}
    </div>
  );
}

function History() {
  const [filter, setFilter] = useState<"all" | "failed" | "dry">("all");
  const q = useQuery({ queryKey: ["runs"], queryFn: () => invoke<Run[]>("get_runs", { ruleId: null }), enabled: inTauri, refetchInterval: 5000 });
  const rules = useQuery({ queryKey: ["rules"], queryFn: () => invoke<{ rules: RuleRow[] }>("list_rules"), enabled: inTauri });
  const name = (id: string) => rules.data?.rules.find((r) => r.id === id)?.name ?? id;
  const rows = (q.data ?? []).filter((r) => filter === "all" || (filter === "failed" ? !r.ok : r.dryRun));
  return (
    <Panel title="Run history" actions={<Select label="" value={filter} onChange={setFilter} options={[{ value: "all", label: "All runs" }, { value: "failed", label: "Failed" }, { value: "dry", label: "Dry runs" }]} className="w-36" />}>
      {rows.length === 0 ? (
        <EmptyState title="No runs yet" />
      ) : (
        <table className="w-full text-xs">
          <thead className="text-left text-muted">
            <tr>
              <th className="py-1 font-normal">When</th>
              <th className="font-normal">Rule</th>
              <th className="font-normal">Trigger</th>
              <th className="font-normal">Result</th>
              <th className="text-right font-normal">Took</th>
              <th className="font-normal" />
            </tr>
          </thead>
          <tbody>
            {rows.map((r) => {
              const moved = r.files.flatMap((g) => g.done.filter((d) => d.ok)).length;
              const undone = r.files.some((g) => g.undone);
              return (
                <tr key={r.id} className="border-t border-border/60 align-top">
                  <td className="whitespace-nowrap py-1 pr-2">{f.dateTime(r.startedAt)}</td>
                  <td className="pr-2">{name(r.ruleId)}</td>
                  <td className="pr-2 text-muted">{r.trigger}</td>
                  <td className={cx("pr-2", r.ok ? "" : "text-crit")}>
                    {r.dryRun && <span className="mr-1 rounded bg-warn/15 px-1 text-[10px] text-warn">DRY RUN</span>}
                    {r.result}
                    {undone && <span className="ml-1 text-muted">(undone)</span>}
                  </td>
                  <td className="num text-right">{r.durationMs} ms</td>
                  <td className="pl-2">
                    {moved > 0 && !undone && (
                      <Button size="sm" variant="ghost" onClick={() => runAction(() => invoke<Issued>("prepare_undo_run", { runId: r.id }), { confirmLabel: "Undo" }).then(() => q.refetch())} icon={<RotateCcw className="size-3.5" />}>
                        Undo
                      </Button>
                    )}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      )}
    </Panel>
  );
}

function Alerts() {
  const qc = useQueryClient();
  const q = useQuery({ queryKey: ["alert-rules"], queryFn: () => invoke<{ rules: AlertRule[]; active: string[] }>("list_alert_rules"), enabled: inTauri, refetchInterval: 5000 });
  const hist = useQuery({ queryKey: ["alert-history"], queryFn: () => invoke<{ id: number; ruleId: string; firedAt: number; resolvedAt: number | null; severity: string; message: string }[]>("get_alert_history", { limit: 100 }), enabled: inTauri, refetchInterval: 5000 });
  const [draft, setDraft] = useState<AlertRule[] | null>(null);
  const rules = draft ?? q.data?.rules ?? [];
  const set = (i: number, p: Partial<AlertRule>) => setDraft(rules.map((r, j) => (j === i ? { ...r, ...p } : r)));
  const save = () =>
    invoke("save_alert_rules", { rules })
      .then(() => (setDraft(null), qc.invalidateQueries({ queryKey: ["alert-rules"] }), toast.success("Alert thresholds saved")))
      .catch((e) => toast.error("Not saved", errorMessage(e)));
  return (
    <div className="space-y-4">
      <Panel title="Thresholds" actions={draft && <Button size="sm" variant="primary" onClick={save} icon={<Save className="size-3.5" />}>Save</Button>}>
        <p className="mb-2 text-xs text-muted">An alert fires when the value stays past the threshold for the set time, and resets only once it is back past the reset value (hysteresis), so it does not flap.</p>
        <table className="w-full text-xs">
          <thead className="text-left text-muted">
            <tr>
              <th className="py-1 font-normal">On</th>
              <th className="font-normal">Alert</th>
              <th className="font-normal">Fires when</th>
              <th className="font-normal">Resets at</th>
              <th className="font-normal">For (s)</th>
              <th className="font-normal">Severity</th>
              <th className="font-normal">State</th>
            </tr>
          </thead>
          <tbody>
            {rules.map((r, i) => (
              <tr key={r.id} className="border-t border-border/60">
                <td className="py-1">
                  <input type="checkbox" aria-label={`Enable ${r.name}`} checked={r.enabled} onChange={(e) => set(i, { enabled: e.target.checked })} />
                </td>
                <td>{r.name}</td>
                <td>
                  {r.op} <input type="number" aria-label={`${r.name} threshold`} className="num h-7 w-16 rounded border border-border bg-panel-2 px-1" value={r.threshold} onChange={(e) => set(i, { threshold: Number(e.target.value) })} />
                  {r.unit}
                </td>
                <td>
                  <input type="number" aria-label={`${r.name} reset value`} className="num h-7 w-16 rounded border border-border bg-panel-2 px-1" value={r.clearAt} onChange={(e) => set(i, { clearAt: Number(e.target.value) })} />
                  {r.unit}
                </td>
                <td>
                  <input type="number" aria-label={`${r.name} duration`} className="num h-7 w-16 rounded border border-border bg-panel-2 px-1" value={r.forSecs} onChange={(e) => set(i, { forSecs: Number(e.target.value) })} />
                </td>
                <td>
                  <select aria-label={`${r.name} severity`} className="h-7 rounded border border-border bg-panel-2" value={r.severity} onChange={(e) => set(i, { severity: e.target.value as AlertRule["severity"] })}>
                    <option value="warning">Warning</option>
                    <option value="critical">Critical</option>
                  </select>
                </td>
                <td>
                  {q.data?.active.includes(r.id) ? <span className="text-warn">● Active</span> : <span className="text-muted">OK</span>}
                  {r.snoozedUntil && r.snoozedUntil > Date.now() ? (
                    <span className="ml-2 text-muted">snoozed until {new Date(r.snoozedUntil).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}</span>
                  ) : (
                    <button className="ml-2 text-accent hover:underline" onClick={() => invoke("snooze_alert", { id: r.id, minutes: 60 }).then(() => q.refetch())}>
                      <BellOff className="inline size-3" /> Snooze 1 h
                    </button>
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </Panel>
      <Panel title="Alert history">
        {hist.data?.length ? (
          <ul className="space-y-1 text-xs">
            {hist.data.map((h) => (
              <li key={h.id} className="flex justify-between gap-3">
                <span className={h.severity === "critical" ? "text-crit" : "text-warn"}>{h.message}</span>
                <span className="whitespace-nowrap text-muted">
                  {f.dateTime(h.firedAt)}
                  {h.resolvedAt ? ` · resolved after ${f.duration((h.resolvedAt - h.firedAt) / 1000)}` : " · still active"}
                </span>
              </li>
            ))}
          </ul>
        ) : (
          <EmptyState title="No alerts so far" />
        )}
      </Panel>
    </div>
  );
}

export default function AutomationPage() {
  const [params, setParams] = useSearchParams();
  const tab = params.get("tab") ?? "rules";
  const info = useQuery({ queryKey: ["app-info"], queryFn: () => invoke<AppInfo>("get_app_info"), enabled: inTauri });
  const home = info.data?.homeDir ?? "C:\\Users\\Public";
  return (
    <Page>
      <PageHeader title="Automation" description="When [something happens], if [conditions], then [do this]. File-moving rules show a dry run first and need your approval before their first real run. Every run is logged; moves can be undone." />
      <Tabs
        value={tab}
        onChange={(v) => setParams({ tab: v }, { replace: true })}
        tabs={[
          { value: "rules", label: "Rules" },
          { value: "history", label: "History" },
          { value: "alerts", label: "Alerts" },
        ]}
      >
        <TabPanel value="rules">
          <Rules home={home} />
        </TabPanel>
        <TabPanel value="history">
          <History />
        </TabPanel>
        <TabPanel value="alerts">
          <Alerts />
        </TabPanel>
      </Tabs>
    </Page>
  );
}
