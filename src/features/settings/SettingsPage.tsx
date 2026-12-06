import { useSearchParams } from "react-router-dom";
import { useQuery } from "@tanstack/react-query";
import { FileText, FolderOpen } from "lucide-react";
import { Page, PageHeader } from "@/components/PageHeader";
import { Button, ComingSoon, Kbd, Panel, Select, Toggle, cx } from "@/components/ui";
import { useSettings, type Settings } from "@/lib/settings";
import { ACCENTS, contrast, customAccent, PANELS, resolveTheme, type AccentName } from "@/lib/theme";
import { errorMessage, invoke, inTauri } from "@/lib/ipc";
import { open, save } from "@tauri-apps/plugin-dialog";
import { runAction, type Issued } from "@/lib/actions";
import { toast } from "@/lib/toast";
import type { AppInfo } from "@/lib/types";
import * as f from "@/lib/format";

const SECTIONS = [
  { id: "appearance", label: "Appearance" },
  { id: "startup", label: "Startup" },
  { id: "refresh", label: "Refresh & power" },
  { id: "notifications", label: "Notifications" },
  { id: "privacy", label: "Privacy" },
  { id: "sensors", label: "Sensors" },
  { id: "data", label: "Data" },
  { id: "shortcuts", label: "Keyboard shortcuts" },
  { id: "about", label: "About" },
];

function Appearance({ s, update }: { s: Settings; update: (p: Partial<Settings>) => void }) {
  const t = resolveTheme(s.theme);
  const custom = customAccent(s.customAccent, t);
  return (
    <Panel title="Appearance">
      <div className="grid max-w-2xl grid-cols-2 gap-4">
        <Select label="Theme" value={s.theme} onChange={(v) => update({ theme: v })} options={[{ value: "dark", label: "Dark" }, { value: "light", label: "Light" }, { value: "system", label: "Follow Windows" }]} />
        <Select label="Density" value={s.density} onChange={(v) => update({ density: v })} options={[{ value: "comfortable", label: "Comfortable" }, { value: "compact", label: "Compact" }]} />
      </div>
      <fieldset className="mt-5">
        <legend className="mb-2 text-xs text-muted">Accent colour</legend>
        <div className="flex flex-wrap gap-3" role="radiogroup">
          {(Object.keys(ACCENTS) as Exclude<AccentName, "custom">[]).map((k) => {
            const a = ACCENTS[k][t];
            return (
              <button
                key={k}
                role="radio"
                aria-checked={s.accent === k}
                onClick={() => update({ accent: k })}
                className={cx("flex items-center gap-2 rounded-[10px] border px-3 py-2 text-sm", s.accent === k ? "border-accent bg-hover" : "border-border hover:bg-hover")}
              >
                <span className="size-4 rounded-full" style={{ background: a.fill }} aria-hidden />
                {ACCENTS[k].label}
                <span className="num text-[10px] text-muted">{contrast(a.fg, PANELS[t][0]).toFixed(1)}:1</span>
              </button>
            );
          })}
          <label className={cx("flex items-center gap-2 rounded-[10px] border px-3 py-2 text-sm", s.accent === "custom" ? "border-accent bg-hover" : "border-border")}>
            <input type="radio" name="accent" className="sr-only" checked={s.accent === "custom"} onChange={() => update({ accent: "custom" })} />
            <input type="color" aria-label="Custom accent colour" value={s.customAccent} onChange={(e) => update({ accent: "custom", customAccent: e.target.value.toUpperCase() })} className="size-5 cursor-pointer rounded border-0 bg-transparent" />
            Custom
          </label>
        </div>
        {s.accent === "custom" && custom.adjusted && (
          <p className="mt-2 text-xs text-warn">
            {s.customAccent} is below 4.5:1 contrast on this theme's panels, so text and lines use {custom.fg} instead (WCAG AA).
          </p>
        )}
        <p className="mt-2 text-xs text-muted">Every preset is checked for WCAG AA (4.5:1) against the panel colours of the current theme; the ratio is shown on each.</p>
      </fieldset>
      <div className="mt-5 max-w-2xl">
        <label className="flex flex-col gap-1 text-xs text-muted">
          Text size: {Math.round(s.fontScale * 100)}%
          <input type="range" min={0.85} max={1.4} step={0.05} value={s.fontScale} onChange={(e) => update({ fontScale: Number(e.target.value) })} aria-valuetext={`${Math.round(s.fontScale * 100)}%`} />
        </label>
        <Toggle label="Reduce motion" description="Turns off animations. Windows' own reduce-motion setting is always respected too." checked={s.reduceMotion} onChange={(v) => update({ reduceMotion: v })} />
      </div>
    </Panel>
  );
}

function Startup({ s, update }: { s: Settings; update: (p: Partial<Settings>) => void }) {
  return (
    <Panel title="Startup">
      <div className="max-w-2xl divide-y divide-border/60">
        <Toggle label="Launch at login" description="Adds a per-user startup entry (no admin)." checked={s.launchAtLogin} onChange={(v) => update({ launchAtLogin: v })} />
        <Toggle label="Start minimised to the tray" checked={s.startMinimized} onChange={(v) => update({ startMinimized: v })} />
        <Toggle label="Closing the window keeps the app in the tray" description="Monitoring keeps running at background intervals. Quit from the tray menu." checked={s.closeToTray} onChange={(v) => update({ closeToTray: v })} />
        <Toggle label="Restore the last page on start" checked={s.restoreLastPage} onChange={(v) => update({ restoreLastPage: v })} />
      </div>
      <p className="mt-4 rounded-xl bg-panel-2 p-3 text-xs text-muted">
        <span className="font-semibold text-text">When you Quit, the app has no effect on your PC.</span> It installs no services, drivers or scheduled tasks and leaves no
        background process behind. Only these stay: your history and settings in the data folder, the login entry if "Launch at login" is on, and Windows settings you
        changed on purpose here (for example a power plan or an app's GPU), which stay until you change them back.
      </p>
    </Panel>
  );
}

function IntervalRow({ label, value, onChange, min, max }: { label: string; value: number; onChange: (v: number) => void; min: number; max: number }) {
  return (
    <label className="flex items-center justify-between gap-4 py-1.5 text-sm">
      <span>{label}</span>
      <span className="flex items-center gap-2">
        <input type="number" min={min / 1000} max={max / 1000} step={0.5} value={value / 1000} onChange={(e) => onChange(Math.round(Number(e.target.value) * 1000))} className="num h-8 w-20 rounded-lg border border-border bg-panel-2 px-2 text-right" />
        <span className="text-xs text-muted">s</span>
      </span>
    </label>
  );
}

function Refresh({ s, update }: { s: Settings; update: (p: Partial<Settings>) => void }) {
  const iv = s.intervals;
  const set = (k: keyof Settings["intervals"]) => (v: number) => update({ intervals: { ...iv, [k]: v } });
  return (
    <Panel title="Refresh & power">
      <div className="grid max-w-3xl grid-cols-2 gap-8">
        <div>
          <h3 className="mb-1 text-xs font-semibold uppercase tracking-wide text-muted">Window visible</h3>
          <IntervalRow label="Fast (CPU, RAM, network)" value={iv.fastMs} onChange={set("fastMs")} min={250} max={10000} />
          <IntervalRow label="Medium (GPU, disk, drives)" value={iv.mediumMs} onChange={set("mediumMs")} min={500} max={30000} />
          <IntervalRow label="Slow (battery)" value={iv.slowMs} onChange={set("slowMs")} min={5000} max={600000} />
        </div>
        <div>
          <h3 className="mb-1 text-xs font-semibold uppercase tracking-wide text-muted">Hidden / in tray</h3>
          <IntervalRow label="Fast" value={iv.backgroundFastMs} onChange={set("backgroundFastMs")} min={1000} max={60000} />
          <IntervalRow label="Medium" value={iv.backgroundMediumMs} onChange={set("backgroundMediumMs")} min={1000} max={120000} />
          <IntervalRow label="Slow" value={iv.backgroundSlowMs} onChange={set("backgroundSlowMs")} min={10000} max={3600000} />
        </div>
      </div>
      <div className="mt-3 max-w-3xl">
        <Toggle label="Battery saver" description="Doubles every interval to reduce the app's own power use." checked={s.batterySaver} onChange={(v) => update({ batterySaver: v })} />
        <p className="text-xs text-muted">While the window is hidden, collectors that only feed on-screen widgets pause entirely.</p>
      </div>
    </Panel>
  );
}

function Sensors({ s, update }: { s: Settings; update: (p: Partial<Settings>) => void }) {
  const collectors = [
    { id: "cpu", label: "CPU" },
    { id: "memory", label: "Memory" },
    { id: "network", label: "Network" },
    { id: "disk", label: "Disks and volumes" },
    { id: "gpu", label: "GPU" },
    { id: "power", label: "Battery and power" },
    { id: "system", label: "System counters" },
  ];
  const disabled = s.sensors.disabledCollectors;
  return (
    <Panel title="Sensors">
      <div className="max-w-2xl">
        <Select label="Temperature unit" value={s.sensors.temperatureUnit} onChange={(v) => update({ sensors: { ...s.sensors, temperatureUnit: v } })} options={[{ value: "c", label: "Celsius (°C)" }, { value: "f", label: "Fahrenheit (°F)" }]} className="w-56" />
        <h3 className="mb-1 mt-5 text-xs font-semibold uppercase tracking-wide text-muted">Collectors</h3>
        <div className="divide-y divide-border/60">
          {collectors.map((c) => (
            <Toggle
              key={c.id}
              label={c.label}
              checked={!disabled.includes(c.id)}
              onChange={(on) => update({ sensors: { ...s.sensors, disabledCollectors: on ? disabled.filter((x) => x !== c.id) : [...disabled, c.id] } })}
            />
          ))}
        </div>
        <h3 className="mb-1 mt-5 text-xs font-semibold uppercase tracking-wide text-muted">Optional sensor driver</h3>
        <p className="mb-2 text-xs text-muted">
          CPU package temperature, fan RPM and voltages need a kernel driver. The optional sidecar would use LibreHardwareMonitor with its current PawnIO driver. WinRing0 is never used (Microsoft Defender flags it: CVE-2020-14979). Nothing is installed unless you agree.
        </p>
        <ComingSoon milestone="a later release (needs your consent on this PC)">Set up sensor driver…</ComingSoon>
      </div>
    </Panel>
  );
}

function Data({ s, info, update }: { s: Settings; info?: AppInfo; update: (p: Partial<Settings>) => void }) {
  const r = s.retention;
  const set = (k: keyof Settings["retention"]) => (e: React.ChangeEvent<HTMLInputElement>) => update({ retention: { ...r, [k]: Number(e.target.value) } });
  return (
    <Panel title="Data">
      <div className="max-w-2xl space-y-2 text-sm">
        <div className="flex justify-between">
          <span className="text-muted">Database size</span>
          <span className="num">{f.bytes(info?.dbSize)}</span>
        </div>
        <div className="flex justify-between">
          <span className="text-muted">Location</span>
          <span className="selectable truncate text-xs">{info?.dataDir}</span>
        </div>
        <h3 className="pt-3 text-xs font-semibold uppercase tracking-wide text-muted">Retention</h3>
        {(
          [
            ["rawHours", "5-second samples (hours)", 1, 168],
            ["minuteDays", "1-minute averages (days)", 1, 365],
            ["hourDays", "1-hour averages (days)", 7, 3650],
            ["eventDays", "Action and run logs (days)", 7, 3650],
          ] as const
        ).map(([k, label, min, max]) => (
          <label key={k} className="flex items-center justify-between">
            <span>{label}</span>
            <input type="number" min={min} max={max} value={r[k]} onChange={set(k)} className="num h-8 w-24 rounded-lg border border-border bg-panel-2 px-2 text-right" />
          </label>
        ))}
        <div className="flex flex-wrap gap-2 pt-3">
          <Button onClick={() => invoke("open_data_folder")} icon={<FolderOpen className="size-4" />}>
            Open data folder
          </Button>
          <Button
            onClick={async () => {
              const p = await save({ defaultPath: `maroons-personal-backup-${new Date().toISOString().slice(0, 10)}.db`, filters: [{ name: "Backup", extensions: ["db"] }] });
              if (p) invoke<string>("backup_now", { path: p }).then((x) => toast.success("Backup saved", x)).catch((e) => toast.error("Backup failed", errorMessage(e)));
            }}
          >
            Back up now…
          </Button>
          <Button
            onClick={async () => {
              const p = await open({ multiple: false, filters: [{ name: "Backup", extensions: ["db"] }] });
              if (typeof p === "string") void runAction(() => invoke<Issued>("prepare_restore", { path: p }), { confirmLabel: "Restore", danger: true });
            }}
          >
            Restore…
          </Button>
          <Button
            onClick={async () => {
              const p = await save({ defaultPath: "maroons-personal-settings.json", filters: [{ name: "Settings", extensions: ["json"] }] });
              if (p) invoke<string>("export_settings", { path: p }).then((x) => toast.success("Settings exported", x)).catch((e) => toast.error("Export failed", errorMessage(e)));
            }}
          >
            Export settings…
          </Button>
          <Button
            onClick={async () => {
              const p = await open({ multiple: false, filters: [{ name: "Settings", extensions: ["json"] }] });
              if (typeof p === "string") void runAction(() => invoke<Issued>("prepare_import_settings", { path: p }), { confirmLabel: "Import" });
            }}
          >
            Import settings…
          </Button>
        </div>
      </div>
    </Panel>
  );
}

function Shortcuts() {
  const rows: [string, string][] = [
    ["Ctrl+K", "Command palette"],
    ["Ctrl+1 … Ctrl+9", "Go to the first nine pages"],
    ["Ctrl+,", "Settings"],
    ["Ctrl+F", "Search on the current page"],
    ["Ctrl+Shift+R", "New report"],
    ["Esc", "Close dialogs"],
  ];
  return (
    <Panel title="Keyboard shortcuts">
      <table className="text-sm">
        <tbody>
          {rows.map(([k, v]) => (
            <tr key={k}>
              <td className="py-1 pr-6">
                <Kbd>{k}</Kbd>
              </td>
              <td>{v}</td>
            </tr>
          ))}
        </tbody>
      </table>
      <div className="mt-4 max-w-md">
        <label className="flex flex-col gap-1 text-xs text-muted">
          Global show/hide hotkey (opt-in; leave empty for none)
          <input placeholder="e.g. Ctrl+Alt+M" defaultValue={useSettings.getState().settings.globalHotkey ?? ""} onBlur={(e) => void useSettings.getState().update({ globalHotkey: e.target.value.trim() || null })} className="h-9 rounded-[10px] border border-border bg-panel-2 px-3 text-sm text-text" />
        </label>
        <p className="mt-1 text-xs text-muted">The game overlay hotkey is set in Game Centre.</p>
      </div>
    </Panel>
  );
}

function About({ info }: { info?: AppInfo }) {
  return (
    <Panel title="About">
      <div className="max-w-2xl space-y-2 text-sm">
        <div>
          Maroon's Personal <span className="num">{info?.version}</span>
        </div>
        <div className="text-muted">Local-first PC control centre. No telemetry. Runs as a standard user.</div>
        <div className="text-xs text-muted">Schema version {info?.schemaVersion}</div>
        <div className="flex gap-2 pt-2">
          <Button onClick={() => invoke("open_log_folder")} icon={<FileText className="size-4" />}>
            Open log folder
          </Button>
        </div>
        <p className="pt-2 text-xs text-muted">
          Built with Tauri, React, Rust, SQLite, uPlot, Radix UI and Lucide icons (MIT/Apache-2.0/ISC licences). NVIDIA sensors via NVML (part of the NVIDIA driver).
        </p>
        <p className="pt-2 text-xs text-muted">Demo Mode (simulated data for development) is not built into this version, so every number you see is real.</p>
      </div>
    </Panel>
  );
}

function Privacy({ s }: { s: Settings }) {
  return (
    <Panel title="Privacy">
      <div className="max-w-2xl space-y-2 text-sm">
        <p>
          <span className="font-semibold text-ok">Data never leaves this PC</span> unless you start a network diagnostic or enable an AI provider.
        </p>
        <ul className="list-disc space-y-1 pl-5 text-xs text-muted">
          <li>No telemetry, analytics or crash uploads.</li>
          <li>History and settings are stored only in the local database.</li>
          <li>AI assistant: {s.ai.enabled ? `on (${s.ai.provider}${s.ai.provider === "ollama" ? ", stays on this PC" : ", cloud"})` : "off"}. Configure it on the AI Assistant page; every request is shown in full before sending.</li>
        </ul>
        <div className="pt-2">
          <Button variant="danger" onClick={() => void runAction(() => invoke<Issued>("prepare_clear_history"), { confirmLabel: "Clear history", danger: true })}>
            Clear all history…
          </Button>
        </div>
      </div>
    </Panel>
  );
}

function Notifications({ s, update }: { s: Settings; update: (p: Partial<Settings>) => void }) {
  const n = s.notifications;
  const set = (p: Partial<Settings["notifications"]>) => update({ notifications: { ...n, ...p } });
  const muted = (k: string) => n.mutedKinds.includes(k);
  const toggleKind = (k: string, on: boolean) => set({ mutedKinds: on ? n.mutedKinds.filter((x) => x !== k) : [...n.mutedKinds, k] });
  return (
    <Panel title="Notifications">
      <div className="max-w-2xl divide-y divide-border/60">
        <Toggle label="Notifications" description="In-app alerts always appear in the bell; this controls everything else." checked={n.enabled} onChange={(v) => set({ enabled: v })} />
        <Toggle label="Windows toast notifications" description="Off = in-app only." checked={n.toasts} onChange={(v) => set({ toasts: v })} disabled={!n.enabled} />
        <Toggle label="Alerts (thresholds)" checked={!muted("alerts")} onChange={(v) => toggleKind("alerts", v)} disabled={!n.enabled} />
        <Toggle label="Automation messages" checked={!muted("automation")} onChange={(v) => toggleKind("automation", v)} disabled={!n.enabled} />
        <Toggle label="Quiet hours" description="No toasts in this window, except critical alerts." checked={n.quietHours} onChange={(v) => set({ quietHours: v })} disabled={!n.enabled} />
        {n.quietHours && (
          <div className="flex gap-3 py-2">
            <label className="flex flex-col gap-1 text-xs text-muted">
              From
              <input type="time" value={n.quietStart} onChange={(e) => set({ quietStart: e.target.value })} className="h-9 rounded-[10px] border border-border bg-panel-2 px-3 text-sm text-text" />
            </label>
            <label className="flex flex-col gap-1 text-xs text-muted">
              To
              <input type="time" value={n.quietEnd} onChange={(e) => set({ quietEnd: e.target.value })} className="h-9 rounded-[10px] border border-border bg-panel-2 px-3 text-sm text-text" />
            </label>
          </div>
        )}
      </div>
      <p className="mt-3 text-xs text-muted">Alert thresholds, durations and snooze are in Automation → Alerts.</p>
    </Panel>
  );
}

export default function SettingsPage() {
  const s = useSettings((x) => x.settings);
  const update = useSettings((x) => x.update);
  const [params, setParams] = useSearchParams();
  const section = params.get("section") ?? "appearance";
  const info = useQuery({ queryKey: ["app-info"], queryFn: () => invoke<AppInfo>("get_app_info"), enabled: inTauri });
  const u = (p: Partial<Settings>) => void update(p);
  return (
    <Page>
      <PageHeader title="Settings" />
      <div className="flex gap-6">
        <nav aria-label="Settings sections" className="w-48 shrink-0">
          <ul className="space-y-0.5">
            {SECTIONS.map((x) => (
              <li key={x.id}>
                <button onClick={() => setParams({ section: x.id }, { replace: true })} aria-current={section === x.id ? "page" : undefined} className={cx("w-full rounded-[10px] px-3 py-2 text-left text-sm", section === x.id ? "bg-hover text-text" : "text-muted hover:bg-hover hover:text-text")}>
                  {x.label}
                </button>
              </li>
            ))}
          </ul>
        </nav>
        <div className="min-w-0 flex-1">
          {section === "appearance" && <Appearance s={s} update={u} />}
          {section === "startup" && <Startup s={s} update={u} />}
          {section === "refresh" && <Refresh s={s} update={u} />}
          {section === "notifications" && <Notifications s={s} update={u} />}
          {section === "privacy" && <Privacy s={s} />}
          {section === "sensors" && <Sensors s={s} update={u} />}
          {section === "data" && <Data s={s} info={info.data} update={u} />}
          {section === "shortcuts" && <Shortcuts />}
          {section === "about" && <About info={info.data} />}
        </div>
      </div>
    </Page>
  );
}
