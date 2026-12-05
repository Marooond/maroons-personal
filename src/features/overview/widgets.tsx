// Overview widgets. Every tile shows a provenance chip and a "How is this measured?" popover.
import type { ReactNode } from "react";
import { useTelemetry, series } from "@/lib/telemetry";
import { useSettings } from "@/lib/settings";
import { hasValue, type Reading } from "@/lib/reading";
import * as f from "@/lib/format";
import { StatusChip, HowMeasured, ReadingValue } from "@/components/Provenance";
import { LiveChart } from "@/components/LiveChart";
import { Bar, cx, toneFor } from "@/components/ui";
import { healthChecks, headline, type CheckLevel } from "./health";
import { AlertTriangle, CheckCircle2, CircleHelp, Info, XCircle, BatteryCharging, Battery } from "lucide-react";

export function Tile({ title, reading, sources, explanation, children, actions }: { title: string; reading?: Reading<unknown> | null; sources: string[]; explanation?: string; children: ReactNode; actions?: ReactNode }) {
  return (
    <div className="flex h-full flex-col overflow-hidden rounded-[14px] border border-border bg-panel">
      <div className="flex items-center gap-2 px-4 pt-3">
        <h3 className="drag-handle flex-1 cursor-default truncate text-[13px] font-semibold text-muted">{title}</h3>
        {actions}
        {reading && <StatusChip reading={reading} />}
        <HowMeasured title={title} sources={sources} explanation={explanation} />
      </div>
      <div className="min-h-0 flex-1 px-4 pb-3 pt-1">{children}</div>
    </div>
  );
}

function Big({ children, sub }: { children: ReactNode; sub?: ReactNode }) {
  return (
    <div className="mb-1">
      <div className="text-[28px] font-semibold leading-tight">{children}</div>
      {sub && <div className="text-xs text-muted">{sub}</div>}
    </div>
  );
}

export function CpuTile() {
  const cpu = useTelemetry((s) => s.sections.cpu);
  return (
    <Tile title="CPU" reading={cpu?.total} sources={[cpu?.total.source ?? "PDH", cpu?.frequencyMhz.source ?? ""].filter(Boolean)} explanation="Overall processor utility across all logical processors, as Task Manager reports it.">
      <Big sub={cpu ? `${cpu.logical} threads · ${hasValue(cpu.frequencyMhz) ? f.mhz(cpu.frequencyMhz.value) : "clock N/A"}` : "…"}>
        <ReadingValue reading={cpu?.total} format={(v) => f.pct(v)} />
      </Big>
      <LiveChart compact series={[{ key: "cpu.total", label: "CPU" }]} height={56} yMax={100} format={(v) => f.pct(v)} label="CPU utilisation, last 2 minutes" />
    </Tile>
  );
}

export function GpuTile() {
  const gpu = useTelemetry((s) => s.sections.gpu);
  const top = gpu?.adapters.slice().sort((a, b) => (b.utilization.value ?? 0) - (a.utilization.value ?? 0))[0];
  return (
    <Tile title="GPU" reading={gpu?.maxUtilization} sources={[gpu?.maxUtilization.source ?? "PDH:GPU Engine", "DXGI"]} explanation="Busiest engine type per adapter (3D, copy, video), summed over processes: the Task Manager method.">
      <Big sub={top ? `${top.name}${gpu && gpu.adapters.length > 1 ? ` (+${gpu.adapters.length - 1} more)` : ""}` : "No GPU adapter"}>
        <ReadingValue reading={gpu?.maxUtilization} format={(v) => f.pct(v)} />
      </Big>
      <LiveChart compact series={[{ key: "gpu.maxUtil", label: "GPU" }]} height={56} yMax={100} format={(v) => f.pct(v)} label="GPU utilisation, last 2 minutes" />
    </Tile>
  );
}

export function MemoryTile() {
  const m = useTelemetry((s) => s.sections.memory);
  const used = m && m.total.value != null && m.available.value != null ? m.total.value - m.available.value : null;
  return (
    <Tile title="Memory" reading={m?.usedPercent} sources={[m?.usedPercent.source ?? "", m?.commitTotal.source ?? ""]} explanation="Used = total minus available (available includes standby cache, which Windows gives back instantly). Commit is memory promised to programs, backed by RAM plus the page file.">
      <Big sub={`${f.bytes(used)} of ${f.bytes(m?.total.value)}`}>
        <ReadingValue reading={m?.usedPercent} format={(v) => f.pct(v)} />
      </Big>
      <div className="mt-2 space-y-2 text-xs">
        <div className="flex justify-between text-muted">
          <span>Commit</span>
          <span className="num">
            {f.bytes(m?.commitTotal.value)} / {f.bytes(m?.commitLimit.value)}
          </span>
        </div>
        <Bar value={m?.commitPercent.value ?? null} tone={toneFor(m?.commitPercent.value, 85, 95)} label="Commit charge" />
      </div>
    </Tile>
  );
}

export function NetworkTile() {
  const n = useTelemetry((s) => s.sections.network);
  const up = n?.adapters.filter((a) => a.connected) ?? [];
  return (
    <Tile title="Network" reading={n?.rxBps} sources={[n?.rxBps.source ?? "GetIfTable2"]} explanation="Bytes in/out per second from the interface counters of physical adapters.">
      {n && !n.connected ? (
        <Big sub="No adapter is connected">Offline</Big>
      ) : (
        <div className="mb-1 flex gap-6">
          <div>
            <div className="text-xs text-muted">↓ Download</div>
            <div className="num text-xl font-semibold">{f.rate(n?.rxBps.value)}</div>
          </div>
          <div>
            <div className="text-xs text-muted">↑ Upload</div>
            <div className="num text-xl font-semibold">{f.rate(n?.txBps.value)}</div>
          </div>
        </div>
      )}
      <div className="truncate text-xs text-muted">{up.map((a) => a.alias).join(", ") || " "}</div>
      <LiveChart compact series={[{ key: "network.rx", label: "Down", color: "--mp-ok" }, { key: "network.tx", label: "Up", color: "--mp-blue" }]} height={44} format={(v) => f.rate(v)} label="Network throughput, last 2 minutes" />
    </Tile>
  );
}

export function DiskTile() {
  const d = useTelemetry((s) => s.sections.disk);
  return (
    <Tile title="Disk activity" reading={d?.maxActivePercent} sources={[d?.maxActivePercent.source ?? "", d?.totalReadBps.source ?? ""]} explanation="Active time of the busiest physical disk (100 − % Idle Time), plus total read and write throughput.">
      <Big sub={`R ${f.rate(d?.totalReadBps.value)} · W ${f.rate(d?.totalWriteBps.value)}`}>
        <ReadingValue reading={d?.maxActivePercent} format={(v) => f.pct(v)} />
      </Big>
      <LiveChart compact series={[{ key: "disk.active", label: "Active" }]} height={56} yMax={100} format={(v) => f.pct(v)} label="Disk active time, last 2 minutes" />
    </Tile>
  );
}

export function TempsTile() {
  const cpu = useTelemetry((s) => s.sections.cpu);
  const gpu = useTelemetry((s) => s.sections.gpu);
  const unit = useSettings((s) => s.settings.sensors.temperatureUnit);
  const zones = cpu?.thermalZones;
  return (
    <Tile title="Temperatures" reading={gpu?.maxTemperature} sources={["NVML", cpu?.packageTemp.source ?? "", zones?.source ?? ""]} explanation="GPU temperature comes from NVIDIA NVML when the GPU is active. CPU package temperature needs a kernel driver, which this app does not install without your consent.">
      <ul className="space-y-2 text-sm">
        <li className="flex items-center justify-between gap-2">
          <span className="text-muted">CPU package</span>
          <span className="flex items-center gap-2">
            <ReadingValue reading={cpu?.packageTemp} format={(v) => f.temp(v, unit)} />
            {cpu && <StatusChip reading={cpu.packageTemp} />}
          </span>
        </li>
        {zones?.value?.map((z) => (
          <li key={z.name} className="flex items-center justify-between gap-2">
            <span className="truncate text-muted" title="ACPI thermal zone: firmware sensor, not the CPU die">ACPI zone {z.name.replace(/^\\_TZ\./, "")}</span>
            <span className="num">{f.temp(z.celsius, unit)}</span>
          </li>
        ))}
        {gpu?.adapters.map((g) => (
          <li key={g.luid} className="flex items-center justify-between gap-2">
            <span className="min-w-0 truncate text-muted" title={g.name}>{g.name}</span>
            <span className="flex shrink-0 items-center gap-2">
              <ReadingValue reading={g.temperature} format={(v) => f.temp(v, unit)} />
              <StatusChip reading={g.temperature} />
            </span>
          </li>
        ))}
      </ul>
    </Tile>
  );
}

export function StorageTile() {
  const d = useTelemetry((s) => s.sections.disk);
  const vols = d?.volumes.value ?? [];
  return (
    <Tile title="Storage" reading={d?.volumes} sources={[d?.volumes.source ?? "GetDiskFreeSpaceExW"]} explanation="Capacity of mounted fixed and removable volumes. Network drives are not polled here (a disconnected share can block).">
      {vols.length === 0 && <div className="text-sm text-muted">No volumes</div>}
      <ul className="space-y-3">
        {vols.map((v) => (
          <li key={v.root}>
            <div className="mb-1 flex justify-between text-xs">
              <span>
                <span className="font-semibold">{v.root.replace("\\", "")}</span> <span className="text-muted">{v.label || (v.driveType === "removable" ? "Removable" : "Local disk")}</span>
              </span>
              <span className="num text-muted">
                {f.bytes(v.free)} free of {f.bytes(v.total)}
              </span>
            </div>
            <Bar value={v.usedPercent} tone={toneFor(v.usedPercent, 90, 95)} label={`${v.root} used`} />
          </li>
        ))}
      </ul>
    </Tile>
  );
}

export function SystemTile() {
  const s = useTelemetry((x) => x.sections.system);
  return (
    <Tile title="System" reading={s?.uptimeSecs} sources={[s?.uptimeSecs.source ?? "", s?.processes.source ?? ""]}>
      <dl className="grid grid-cols-2 gap-x-4 gap-y-2 text-sm">
        <dt className="text-muted">Uptime</dt>
        <dd className="num text-right">{f.duration(s?.uptimeSecs.value)}</dd>
        <dt className="text-muted">Processes</dt>
        <dd className="num text-right">{f.num(s?.processes.value)}</dd>
        <dt className="text-muted">Threads</dt>
        <dd className="num text-right">{f.num(s?.threads.value)}</dd>
        <dt className="text-muted">Handles</dt>
        <dd className="num text-right">{f.num(s?.handles.value)}</dd>
      </dl>
    </Tile>
  );
}

export function BatteryTile() {
  const p = useTelemetry((s) => s.sections.power);
  if (!p) return <Tile title="Battery" sources={["GetSystemPowerStatus"]}>…</Tile>;
  if (!p.hasBattery) return null;
  const Icon = p.charging ? BatteryCharging : Battery;
  return (
    <Tile title="Battery" reading={p.percent ?? undefined} sources={["Win32:GetSystemPowerStatus", p.rateW?.source ?? "", p.wearPercent?.source ?? ""].filter(Boolean)}>
      <Big sub={p.acOnline ? (p.charging ? "Plugged in, charging" : "Plugged in") : p.secondsRemaining?.value != null ? `${f.duration(p.secondsRemaining.value)} remaining` : "On battery"}>
        <span className="inline-flex items-center gap-2">
          <Icon className="size-6 text-muted" aria-hidden />
          <ReadingValue reading={p.percent} format={(v) => f.pct(v)} />
        </span>
      </Big>
      <dl className="grid grid-cols-2 gap-y-1 text-xs">
        <dt className="text-muted">Rate</dt>
        <dd className="text-right">
          <ReadingValue reading={p.rateW} format={(v) => `${v > 0 ? "+" : ""}${v.toFixed(1)} W`} />
        </dd>
        <dt className="text-muted">Wear</dt>
        <dd className="text-right">
          <ReadingValue reading={p.wearPercent} format={(v) => f.pct(v, 1)} />
        </dd>
        <dt className="text-muted">Battery saver</dt>
        <dd className="text-right">{p.batterySaver ? "On" : "Off"}</dd>
      </dl>
    </Tile>
  );
}

const LEVEL_ICON: Record<CheckLevel, typeof Info> = { ok: CheckCircle2, warn: AlertTriangle, crit: XCircle, info: Info, unknown: CircleHelp };
const LEVEL_TONE: Record<CheckLevel, string> = { ok: "text-ok", warn: "text-warn", crit: "text-crit", info: "text-muted", unknown: "text-muted" };
const LEVEL_TEXT: Record<CheckLevel, string> = { ok: "OK", warn: "Warning", crit: "Critical", info: "Info", unknown: "Pending" };

export function HealthTile() {
  const sections = useTelemetry((s) => s.sections);
  const errors = useTelemetry((s) => s.errors);
  useTelemetry((s) => s.lastFrameAt); // re-evaluate each frame
  const checks = healthChecks(sections, errors, series);
  const h = headline(checks);
  const HIcon = LEVEL_ICON[h.level];
  return (
    <Tile title="Health summary" sources={["Checks below, evaluated from live telemetry"]} explanation="There is no hidden score. Each check lists its rule and the evidence. Hover a row for the rule.">
      <div className={cx("mb-3 flex items-center gap-2 text-base font-semibold", LEVEL_TONE[h.level])} role="status" aria-live="polite">
        <HIcon className="size-5" aria-hidden />
        <span className="text-text">{h.text}</span>
      </div>
      <ul className="space-y-1.5 overflow-y-auto pr-1" style={{ maxHeight: "calc(100% - 40px)" }}>
        {checks.map((c) => {
          const Icon = LEVEL_ICON[c.level];
          return (
            <li key={c.id} className="flex gap-2 text-xs" title={`Rule: ${c.rule}`}>
              <Icon className={cx("mt-0.5 size-3.5 shrink-0", LEVEL_TONE[c.level])} aria-hidden />
              <span className="sr-only">{LEVEL_TEXT[c.level]}:</span>
              <span>
                <span className="text-text">{c.title}</span>
                <span className="text-muted"> · {c.evidence}</span>
              </span>
            </li>
          );
        })}
      </ul>
    </Tile>
  );
}
