import { useMemo, useState } from "react";
import { useSearchParams } from "react-router-dom";
import { useQuery } from "@tanstack/react-query";
import { RefreshCw, ShieldAlert } from "lucide-react";
import { Page, PageHeader } from "@/components/PageHeader";
import { Bar, Button, Panel, Select, TabPanel, Tabs, toneFor, cx } from "@/components/ui";
import { HowMeasured, ReadingValue, StatusChip } from "@/components/Provenance";
import { ErrorState, LoadingBlock, EmptyState } from "@/components/States";
import { LiveChart } from "@/components/LiveChart";
import { useTelemetry } from "@/lib/telemetry";
import { useSettings } from "@/lib/settings";
import { invoke, errorMessage, inTauri } from "@/lib/ipc";
import type { Reading } from "@/lib/reading";
import type { SensorCapability } from "@/lib/types";
import * as f from "@/lib/format";

function Row({ label, reading, format, extra }: { label: string; reading: Reading<number> | null | undefined; format: (v: number) => string; extra?: React.ReactNode }) {
  return (
    <div className="flex items-center justify-between gap-3 border-b border-border/60 py-1.5 text-sm last:border-0">
      <span className="text-muted">{label}</span>
      <span className="flex items-center gap-2">
        {extra}
        <ReadingValue reading={reading} format={format} />
        {reading && <StatusChip reading={reading} />}
      </span>
    </div>
  );
}

function Sensors() {
  const s = useTelemetry((x) => x.sections);
  const unit = useSettings((x) => x.settings.sensors.temperatureUnit);
  const cpu = s.cpu;
  const mem = s.memory;
  return (
    <div className="grid grid-cols-1 gap-4 xl:grid-cols-2">
      <Panel title={cpu?.name ?? "CPU"} actions={<HowMeasured title="CPU" sources={[cpu?.total.source ?? "", cpu?.perCore.source ?? "", cpu?.frequencyMhz.source ?? ""]} />}>
        <Row label="Utilisation" reading={cpu?.total} format={(v) => f.pct(v, 1)} />
        <Row label="Effective clock" reading={cpu?.frequencyMhz} format={f.mhz} />
        <Row label="Base clock" reading={cpu?.baseMhz} format={f.mhz} />
        <Row label="Package temperature" reading={cpu?.packageTemp} format={(v) => f.temp(v, unit)} />
        {cpu?.thermalZones.value?.map((z) => (
          <Row key={z.name} label={`ACPI thermal zone ${z.name}`} reading={{ ...cpu.thermalZones, value: z.celsius }} format={(v) => f.temp(v, unit)} />
        ))}
        {cpu?.thermalZones.value === null && <Row label="ACPI thermal zone" reading={cpu.thermalZones as unknown as Reading<number>} format={(v) => f.temp(v, unit)} />}
        <Row label="Processor queue" reading={cpu?.queueLength} format={(v) => f.num(v)} />
        <Row label="Context switches" reading={cpu?.contextSwitches} format={(v) => `${f.num(v)}/s`} />
        <div className="mt-3">
          <div className="mb-2 text-xs text-muted">Per logical processor</div>
          <div className="grid grid-cols-4 gap-x-4 gap-y-2">
            {cpu?.perCore.value?.map((v, i) => (
              <div key={i} title={`CPU ${i}: ${f.pct(v)}`}>
                <div className="mb-0.5 flex justify-between text-[11px]">
                  <span className="text-muted">CPU {i}</span>
                  <span className="num">{v.toFixed(0)}%</span>
                </div>
                <Bar value={v} tone={toneFor(v, 85, 97)} label={`CPU ${i}`} />
              </div>
            ))}
          </div>
        </div>
        <div className="mt-4">
          <LiveChart series={[{ key: "cpu.total", label: "CPU" }]} height={120} yMax={100} format={(v) => f.pct(v)} label="CPU utilisation, last 2 minutes" />
        </div>
      </Panel>

      <div className="space-y-4">
        {(s.gpu?.adapters ?? []).map((g) => (
          <Panel key={g.luid} title={g.name} actions={<HowMeasured title={g.name} sources={[g.utilization.source, g.dedicatedUsed.source, g.temperature.source]} explanation={g.active ? undefined : "NVML sensors are read only while the GPU is active, so polling never wakes a sleeping laptop GPU."} />}>
            <Row label="Utilisation" reading={g.utilization} format={(v) => f.pct(v, 1)} />
            {g.engines.value && Object.keys(g.engines.value).length > 0 && (
              <div className="my-2 flex flex-wrap gap-x-4 gap-y-1 text-xs text-muted">
                {Object.entries(g.engines.value).map(([k, v]) => (
                  <span key={k}>
                    {k} <span className="num text-text">{v.toFixed(0)}%</span>
                  </span>
                ))}
              </div>
            )}
            <Row label="Dedicated VRAM used" reading={g.dedicatedUsed} format={(v) => `${f.bytes(v)} of ${f.bytes(g.dedicatedTotal.value)}`} />
            <Row label="Shared memory used" reading={g.sharedUsed} format={(v) => f.bytes(v)} />
            <Row label="Temperature" reading={g.temperature} format={(v) => f.temp(v, unit)} />
            <Row label="Power draw" reading={g.powerW} format={(v) => `${v.toFixed(1)} W`} />
            <Row label="Core clock" reading={g.clockMhz} format={f.mhz} />
            <Row label="Memory clock" reading={g.memoryClockMhz} format={f.mhz} />
            <Row label="Fan" reading={g.fanPercent} format={(v) => f.pct(v)} />
            <div className="mt-3">
              <LiveChart series={[{ key: `gpu.${g.luid}.util`, label: "Utilisation" }]} height={90} yMax={100} format={(v) => f.pct(v)} label={`${g.name} utilisation`} />
            </div>
          </Panel>
        ))}
        {s.gpu && s.gpu.adapters.length === 0 && (
          <Panel title="GPU">
            <EmptyState title="No hardware GPU adapter found" body="DXGI reported only software adapters." />
          </Panel>
        )}
      </div>

      <Panel title="Memory" actions={<HowMeasured title="Memory" sources={[mem?.total.source ?? "", mem?.commitTotal.source ?? "", mem?.standby.source ?? ""]} />}>
        <Row label="Total" reading={mem?.total} format={f.bytes} />
        <Row label="In use" reading={mem?.inUse} format={f.bytes} />
        <Row label="Modified (waiting to be written)" reading={mem?.modified} format={f.bytes} />
        <Row label="Standby (cache)" reading={mem?.standby} format={f.bytes} />
        <Row label="Free" reading={mem?.free} format={f.bytes} />
        <Row label="Committed" reading={mem?.commitTotal} format={(v) => `${f.bytes(v)} of ${f.bytes(mem?.commitLimit.value)}`} />
        <Row label="Paged / non-paged pool" reading={mem?.pagedPool} format={(v) => `${f.bytes(v)} / ${f.bytes(mem?.nonpagedPool.value)}`} />
        <Row label="Hard faults (pages read from disk)" reading={mem?.pagesInput} format={(v) => `${f.num(v)}/s`} />
      </Panel>

      <Panel title="Disks">
        {(s.disk?.disks.value ?? []).map((d) => (
          <div key={d.instance} className="mb-3">
            <div className="mb-1 flex justify-between text-sm">
              <span>Disk {d.instance}</span>
              <span className="num text-xs text-muted">
                R {f.rate(d.readBps)} · W {f.rate(d.writeBps)} · queue {d.queue.toFixed(0)} · {d.latencyMs.toFixed(1)} ms
              </span>
            </div>
            <Bar value={d.activePercent} tone={toneFor(d.activePercent, 90, 98)} label={`Disk ${d.instance} active`} />
          </div>
        ))}
        {s.disk && <StatusChip reading={s.disk.disks} />}
      </Panel>

      {s.power?.hasBattery && (
        <Panel title="Battery">
          <Row label="Charge" reading={s.power.percent} format={(v) => f.pct(v)} />
          <Row label="Charge / discharge rate" reading={s.power.rateW} format={(v) => `${v.toFixed(1)} W`} />
          <Row label="Design capacity" reading={s.power.designCapacityMwh} format={(v) => `${(v / 1000).toFixed(1)} Wh`} />
          <Row label="Full-charge capacity" reading={s.power.fullChargeCapacityMwh} format={(v) => `${(v / 1000).toFixed(1)} Wh`} />
          <Row label="Wear" reading={s.power.wearPercent} format={(v) => f.pct(v, 1)} />
          <Row label="Cycle count" reading={s.power.cycleCount} format={(v) => f.num(v)} />
        </Panel>
      )}
    </div>
  );
}

type Inv = {
  collectedAt: number;
  os: Reading<Record<string, string | null>>;
  cpu: Reading<Record<string, string | number | boolean | null>>;
  gpus: Reading<{ name: string; vendor: string; dedicatedVram: number | null; sharedMemory: number | null; driverVersion: string | null; driverDate: string | null }[]>;
  board: Reading<Record<string, string | null>>;
  memory: Reading<{ slot: string | null; bank: string | null; capacity: number | null; speedMts: number | null; configuredSpeedMts: number | null; manufacturer: string | null; partNumber: string | null; kind: string | null }[]>;
  storage: Reading<{ model: string | null; bus: string; media: string; size: number | null; health: string; firmware: string | null; reliability: Reading<Record<string, number>> }[]>;
  displays: Reading<{ name: string; width: number | null; height: number | null; refreshHz: number | null; hdrSupported: boolean | null; hdrEnabled: boolean | null; bitsPerChannel: number | null; connection: string }[]>;
  peripherals: Reading<{ class: string; devices: { name: string; manufacturer: string | null; status: string | null; problem: boolean }[] }[]>;
};

function KV({ rows }: { rows: [string, React.ReactNode][] }) {
  return (
    <dl className="grid grid-cols-[minmax(140px,auto)_1fr] gap-x-4 gap-y-1 text-sm">
      {rows.map(([k, v]) => (
        <div key={k} className="contents">
          <dt className="text-muted">{k}</dt>
          <dd className="selectable">{v ?? <span className="text-muted">Not reported</span>}</dd>
        </div>
      ))}
    </dl>
  );
}

function Section<T>({ title, r, children }: { title: string; r: Reading<T>; children: (v: T) => React.ReactNode }) {
  return (
    <Panel title={title} actions={<StatusChip reading={r} />}>
      {r.value === null ? <div className="text-sm text-muted">{r.note}</div> : children(r.value)}
    </Panel>
  );
}

function Inventory() {
  const q = useQuery({ queryKey: ["inventory"], queryFn: () => invoke<Inv>("get_inventory", { refresh: false }), enabled: inTauri, staleTime: Infinity });
  const [refreshing, setRefreshing] = useState(false);
  const [openClass, setOpenClass] = useState<string | null>(null);
  if (q.isLoading) return <LoadingBlock rows={8} label="Collecting hardware inventory" />;
  if (q.error) return <ErrorState message={errorMessage(q.error)} onRetry={() => q.refetch()} />;
  const inv = q.data;
  if (!inv) return <EmptyState title="Inventory needs the desktop app" />;
  const refresh = async () => {
    setRefreshing(true);
    try {
      const v = await invoke<Inv>("get_inventory", { refresh: true });
      q.refetch();
      void v;
    } finally {
      setRefreshing(false);
    }
  };
  return (
    <div className="space-y-4">
      <div className="flex items-center justify-between text-xs text-muted">
        <span>Collected {f.dateTime(inv.collectedAt)}</span>
        <Button size="sm" onClick={refresh} loading={refreshing} icon={<RefreshCw className="size-3.5" />}>
          Refresh
        </Button>
      </div>
      <div className="grid grid-cols-1 gap-4 xl:grid-cols-2">
        <Section title="Processor" r={inv.cpu}>
          {(c) => (
            <KV
              rows={[
                ["Model", c.name as string],
                ["Cores / threads", `${c.cores ?? "?"} / ${c.threads ?? "?"}`],
                ["Base clock", c.baseMhz ? f.mhz(c.baseMhz as number) : null],
                ["Boost clock", <span className="text-muted">Not exposed by Windows</span>],
                ["L2 / L3 cache", `${f.bytes(((c.l2Kb as number) ?? 0) * 1024)} / ${f.bytes(((c.l3Kb as number) ?? 0) * 1024)}`],
                ["Socket", c.socket as string],
                ["Virtualisation", c.virtualization === null ? null : c.virtualization ? "Enabled in firmware" : "Disabled"],
              ]}
            />
          )}
        </Section>
        <Section title="System & firmware" r={inv.board}>
          {(b) => (
            <KV
              rows={[
                ["Manufacturer", b.systemManufacturer],
                ["Model", b.systemModel],
                ["Motherboard", [b.boardManufacturer, b.boardProduct].filter(Boolean).join(" ") || null],
                ["BIOS", [b.biosVendor, b.biosVersion].filter(Boolean).join(" ") || null],
                ["BIOS date", b.biosDate],
              ]}
            />
          )}
        </Section>
        <Section title="Graphics" r={inv.gpus}>
          {(gs) => (
            <div className="space-y-3">
              {gs.map((g) => (
                <KV key={g.name} rows={[["Adapter", g.name], ["Dedicated VRAM", f.bytes(g.dedicatedVram)], ["Shared memory", f.bytes(g.sharedMemory)], ["Driver", g.driverVersion ? `${g.driverVersion} (${g.driverDate ?? "date unknown"})` : null]]} />
              ))}
            </div>
          )}
        </Section>
        <Section title="Memory modules" r={inv.memory}>
          {(ms) => (
            <table className="w-full text-sm">
              <thead className="text-left text-xs text-muted">
                <tr>
                  <th className="font-normal">Slot</th>
                  <th className="font-normal">Size</th>
                  <th className="font-normal">Type / speed</th>
                  <th className="font-normal">Part</th>
                </tr>
              </thead>
              <tbody>
                {ms.map((m, i) => (
                  <tr key={i} className="border-t border-border/60">
                    <td className="py-1">{[m.bank, m.slot].filter(Boolean).join(" · ")}</td>
                    <td className="num">{f.bytes(m.capacity)}</td>
                    <td>
                      {m.kind} {m.configuredSpeedMts ?? m.speedMts} MT/s
                    </td>
                    <td className="selectable">
                      {m.manufacturer} {m.partNumber}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </Section>
        <Section title="Storage devices" r={inv.storage}>
          {(ds) => (
            <div className="space-y-3">
              {ds.map((d, i) => (
                <div key={i}>
                  <KV rows={[["Model", d.model], ["Type", `${d.media} · ${d.bus}`], ["Capacity", f.bytes(d.size)], ["Health (Windows)", d.health], ["Firmware", d.firmware]]} />
                  <div className="mt-1 flex items-center gap-2 text-xs text-muted">
                    SMART / reliability counters:
                    {d.reliability.value ? (
                      <span>
                        {Object.entries(d.reliability.value)
                          .map(([k, v]) => `${k} ${v}`)
                          .join(" · ")}
                      </span>
                    ) : (
                      <span className="inline-flex items-center gap-1">
                        <ShieldAlert className="size-3.5 text-warn" aria-hidden /> {d.reliability.note}
                      </span>
                    )}
                    <StatusChip reading={d.reliability} />
                  </div>
                </div>
              ))}
            </div>
          )}
        </Section>
        <Section title="Displays" r={inv.displays}>
          {(ds) => (
            <div className="space-y-3">
              {ds.map((d, i) => (
                <KV
                  key={i}
                  rows={[
                    ["Display", d.name],
                    ["Resolution", d.width ? `${d.width} × ${d.height}` : null],
                    ["Refresh rate", d.refreshHz ? `${d.refreshHz} Hz` : null],
                    ["HDR", d.hdrSupported === null ? null : d.hdrSupported ? (d.hdrEnabled ? "Supported, on" : "Supported, off") : "Not supported"],
                    ["Colour depth", d.bitsPerChannel ? `${d.bitsPerChannel}-bit` : null],
                    ["Connection", d.connection],
                  ]}
                />
              ))}
            </div>
          )}
        </Section>
        <Section title="Operating system" r={inv.os}>
          {(o) => <KV rows={[["Edition", o.caption], ["Version", o.version ? `${o.version} (build ${o.build})` : null], ["Architecture", o.architecture], ["Installed", o.installDate]]} />}
        </Section>
      </div>
      <Section title="Peripherals and devices" r={inv.peripherals}>
        {(cls) => (
          <div className="divide-y divide-border/60">
            {cls.map((c) => {
              const problems = c.devices.filter((d) => d.problem).length;
              const open = openClass === c.class;
              return (
                <div key={c.class}>
                  <button className="flex w-full items-center justify-between py-2 text-left text-sm hover:text-accent" aria-expanded={open} onClick={() => setOpenClass(open ? null : c.class)}>
                    <span>{c.class}</span>
                    <span className="text-xs text-muted">
                      {c.devices.length} device{c.devices.length === 1 ? "" : "s"}
                      {problems > 0 && <span className="ml-2 text-warn">⚠ {problems} with a problem</span>}
                    </span>
                  </button>
                  {open && (
                    <ul className="mb-2 space-y-1 pl-4 text-xs">
                      {c.devices.map((d, i) => (
                        <li key={i} className="flex justify-between gap-4">
                          <span className="selectable">{d.name}</span>
                          <span className={d.problem ? "text-warn" : "text-muted"}>{d.status}</span>
                        </li>
                      ))}
                    </ul>
                  )}
                </div>
              );
            })}
          </div>
        )}
      </Section>
    </div>
  );
}

const STATUS_ORDER: Record<string, number> = { error: 0, permission_required: 1, unsupported: 2, unavailable: 3, cached: 4, live: 5, simulated: 6 };

function Availability() {
  const q = useQuery({ queryKey: ["capabilities"], queryFn: () => invoke<SensorCapability[]>("get_capabilities"), enabled: inTauri, refetchInterval: (qq) => (qq.state.data?.length ? false : 1000) });
  const gpu = useTelemetry((s) => s.sections.gpu);
  if (q.isLoading) return <LoadingBlock rows={8} />;
  if (q.error) return <ErrorState message={errorMessage(q.error)} onRetry={() => q.refetch()} />;
  // NVML sensors are only probed while the GPU is awake; once a real read has
  // happened, show what the GPU actually reported instead of the startup guess.
  const learned = (c: SensorCapability): SensorCapability => {
    const m = /^gpu\.(luid_[^.]+)\.(temp|power|clock|fan)$/.exec(c.id);
    const a = m && gpu?.adapters.find((x) => x.luid === m[1]);
    if (!m || !a) return c;
    const r = { temp: a.temperature, power: a.powerW, clock: a.clockMhz, fan: a.fanPercent }[m[2] as "temp"];
    if (!r || r.status === "unavailable") return c;
    return { ...c, status: r.status, note: r.note ?? c.note };
  };
  const caps = (q.data ?? []).map(learned).sort((a, b) => a.group.localeCompare(b.group) || (STATUS_ORDER[a.status] ?? 9) - (STATUS_ORDER[b.status] ?? 9));
  const counts = caps.reduce<Record<string, number>>((acc, c) => ((acc[c.status] = (acc[c.status] ?? 0) + 1), acc), {});
  return (
    <Panel title="Sensor availability on this PC">
      <p className="mb-3 text-xs text-muted">
        Discovered at startup. {counts.live ?? 0} available · {(counts.unsupported ?? 0) + (counts.unavailable ?? 0)} not available · {counts.permission_required ?? 0} need administrator · {counts.error ?? 0} errors.
      </p>
      <table className="w-full text-sm">
        <thead className="text-left text-xs text-muted">
          <tr>
            <th className="py-1 font-normal">Sensor</th>
            <th className="font-normal">Group</th>
            <th className="font-normal">Status</th>
            <th className="font-normal">Source</th>
            <th className="font-normal">Reason</th>
          </tr>
        </thead>
        <tbody>
          {caps.map((c) => (
            <tr key={c.id} className="border-t border-border/60 align-top">
              <td className="py-1.5 pr-3">{c.label}</td>
              <td className="pr-3 text-muted">{c.group}</td>
              <td className="pr-3">
                <StatusChip reading={{ status: c.status, source: c.source, note: c.note, sampledAt: Date.now() }} />
              </td>
              <td className="num pr-3 text-xs text-muted selectable">{c.source}</td>
              <td className="text-xs text-muted">{c.note}</td>
            </tr>
          ))}
        </tbody>
      </table>
      <div className="mt-4 rounded-xl border border-border bg-panel-2 p-3 text-xs text-muted">
        <span className="font-semibold text-text">CPU package temperature, fans and voltages</span> need a kernel driver. An optional LibreHardwareMonitor-based sensor
        sidecar (PawnIO driver, never WinRing0) can be enabled later in Settings → Sensors, only with your explicit consent. It is off and not installed.
      </div>
    </Panel>
  );
}

const RANGES = [
  { value: "3600000", label: "1 hour" },
  { value: "86400000", label: "24 hours" },
  { value: "604800000", label: "7 days" },
  { value: "2592000000", label: "30 days" },
];

function History() {
  const gpu = useTelemetry((s) => s.sections.gpu);
  const metrics = useMemo(() => {
    const m: { key: string; label: string; fmt: (v: number) => string; max?: number }[] = [
      { key: "cpu.total", label: "CPU utilisation", fmt: (v) => f.pct(v), max: 100 },
      { key: "memory.usedPercent", label: "Memory used", fmt: (v) => f.pct(v), max: 100 },
      { key: "memory.commitPercent", label: "Commit charge", fmt: (v) => f.pct(v), max: 100 },
      { key: "disk.active", label: "Disk active time", fmt: (v) => f.pct(v), max: 100 },
      { key: "network.rx", label: "Network download", fmt: f.rate },
      { key: "network.tx", label: "Network upload", fmt: f.rate },
      { key: "cpu.thermalZone", label: "ACPI thermal zone", fmt: (v) => f.temp(v) },
      { key: "power.battery", label: "Battery charge", fmt: (v) => f.pct(v), max: 100 },
    ];
    for (const g of gpu?.adapters ?? []) {
      m.push({ key: `gpu.${g.luid}.util`, label: `${g.name} utilisation`, fmt: (v) => f.pct(v), max: 100 });
      m.push({ key: `gpu.${g.luid}.temp`, label: `${g.name} temperature`, fmt: (v) => f.temp(v) });
    }
    return m;
  }, [gpu?.adapters.map((a) => a.luid).join()]);
  const [key, setKey] = useState("cpu.total");
  const [range, setRange] = useState("3600000");
  const metric = metrics.find((m) => m.key === key) ?? metrics[0]!;
  const q = useQuery({
    queryKey: ["history", key, range],
    queryFn: () => invoke<{ resolution: string; series: Record<string, [number, number, number, number][]> }>("get_history", { keys: [key], rangeMs: Number(range) }),
    enabled: inTauri,
    refetchInterval: 30_000,
  });
  const rows = q.data?.series[key] ?? [];
  const data = useMemo(() => ({ t: rows.map((r) => r[0] / 1000), values: [rows.map((r) => r[1]), rows.map((r) => r[3])] }), [rows]);
  return (
    <Panel
      title="History"
      actions={
        <div className="flex gap-2">
          <Select label="Metric" value={key} onChange={setKey} options={metrics.map((m) => ({ value: m.key, label: m.label }))} className="w-64" />
          <Select label="Range" value={range} onChange={setRange} options={RANGES} className="w-32" />
        </div>
      }
    >
      {q.isLoading ? (
        <LoadingBlock rows={4} />
      ) : q.error ? (
        <ErrorState message={errorMessage(q.error)} onRetry={() => q.refetch()} />
      ) : rows.length === 0 ? (
        <EmptyState title="No history yet for this range" body="History is recorded every 5 seconds while the app runs, rolled up to 1-minute and 1-hour averages. Longer ranges fill in over time." />
      ) : (
        <>
          <p className="mb-2 text-xs text-muted">
            {rows.length} points · resolution {q.data?.resolution === "s5" ? "5 s" : q.data?.resolution === "m1" ? "1 min" : q.data?.resolution === "h1" ? "1 h" : "raw"} · line = average, faint = peak in each interval
          </p>
          <LiveChart data={data} series={[{ key: `${key}:avg`, label: "Average" }, { key: `${key}:max`, label: "Peak", color: "--mp-muted" }]} height={260} yMax={metric.max} format={metric.fmt} label={`${metric.label} history`} />
        </>
      )}
      <p className="mt-3 text-xs text-muted">Warning thresholds per sensor (with hysteresis and minimum duration) are configured in the alerts engine, delivered with milestone M6.</p>
    </Panel>
  );
}

export default function HardwarePage() {
  const [params, setParams] = useSearchParams();
  const tab = params.get("tab") ?? "sensors";
  return (
    <Page>
      <PageHeader title="Hardware" description="Inventory, live sensors and what this PC can and cannot report, with the reason." />
      <Tabs
        value={tab}
        onChange={(v) => setParams({ tab: v }, { replace: true })}
        tabs={[
          { value: "sensors", label: "Sensors" },
          { value: "inventory", label: "Inventory" },
          { value: "availability", label: "Sensor availability" },
          { value: "history", label: "History" },
        ]}
      >
        <TabPanel value="sensors">
          <Sensors />
        </TabPanel>
        <TabPanel value="inventory">
          <Inventory />
        </TabPanel>
        <TabPanel value="availability">
          <Availability />
        </TabPanel>
        <TabPanel value="history">
          <History />
        </TabPanel>
      </Tabs>
      <span className={cx("hidden")} />
    </Page>
  );
}
