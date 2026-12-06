// Performance modes: one switch for the Windows power mode and (on Lenovo
// Legion, with the helper) the firmware thermal/fan mode, plus live
// temperatures, fans and clocks. Everything is put back when the app quits.
import { useEffect } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Feather, Fan, Gauge, Rocket, RotateCcw, Scale, ShieldCheck, Trash2 } from "lucide-react";
import { Page, PageHeader } from "@/components/PageHeader";
import { Button, Panel, cx } from "@/components/ui";
import { ErrorState, LoadingBlock } from "@/components/States";
import { useTelemetry } from "@/lib/telemetry";
import { errorMessage, inTauri, invoke } from "@/lib/ipc";
import { runAction, type Issued } from "@/lib/actions";
import { toast } from "@/lib/toast";
import * as f from "@/lib/format";
import { type Mode, type PerfInfo, type PerfLive, MODES, fanText, thermalLabel } from "./model";

const ICONS = { quiet: Feather, balanced: Scale, performance: Rocket } as const;

function useAct() {
  const qc = useQueryClient();
  return async (prepare: () => Promise<Issued>, confirmLabel: string) => {
    try {
      await runAction(prepare, { confirmLabel });
    } catch (e) {
      toast.error("Could not change the mode", errorMessage(e));
    } finally {
      await qc.invalidateQueries({ queryKey: ["perf"] });
    }
  };
}

function Stat({ label, value, sub }: { label: string; value: string; sub?: string }) {
  return (
    <div className="rounded-xl bg-panel-2 p-3">
      <div className="text-xs text-muted">{label}</div>
      <div className="num mt-1 text-xl font-semibold">{value}</div>
      {sub && <div className="mt-0.5 text-[11px] text-muted">{sub}</div>}
    </div>
  );
}

function Live({ info }: { info: PerfInfo }) {
  const cpu = useTelemetry((s) => s.sections.cpu);
  const gpu = useTelemetry((s) => s.sections.gpu);
  const dgpu = gpu?.adapters.find((a) => a.vendor === "NVIDIA") ?? gpu?.adapters[0];
  const live = useQuery({
    queryKey: ["perf-live"],
    queryFn: () => invoke<PerfLive | null>("get_perf_live"),
    enabled: inTauri && info.helper.installed,
    refetchInterval: 2000,
  });
  // Stop the helper's watch as soon as the page closes.
  useEffect(() => () => void invoke("stop_perf_live").catch(() => {}), []);
  const l = live.data;
  const helperNote = !info.helper.supported ? "Not available on this PC" : !info.helper.installed ? "Needs the helper" : !l ? "Starting…" : undefined;
  return (
    <Panel title="Live">
      <div className="grid grid-cols-2 gap-3 md:grid-cols-4">
        <Stat label="CPU load" value={cpu?.total.value != null ? f.pct(cpu.total.value, 0) : "—"} sub={cpu?.frequencyMhz.value ? `${(cpu.frequencyMhz.value / 1000).toFixed(2)} GHz` : undefined} />
        <Stat label="CPU temperature" value={l?.cpuTemp != null ? `${l.cpuTemp} °C` : "—"} sub={l?.cpuTemp != null ? "From the Legion firmware" : helperNote} />
        <Stat label="GPU load" value={dgpu?.utilization.value != null ? f.pct(dgpu.utilization.value, 0) : "—"} sub={dgpu?.name} />
        <Stat
          label="GPU temperature"
          value={dgpu?.temperature.value != null ? `${Math.round(dgpu.temperature.value)} °C` : l?.gpuTemp != null ? `${l.gpuTemp} °C` : "—"}
          sub={dgpu?.powerW.value != null ? `${dgpu.powerW.value.toFixed(0)} W${dgpu.clockMhz.value ? ` · ${Math.round(dgpu.clockMhz.value)} MHz` : ""}` : dgpu?.temperature.note ?? undefined}
        />
        <Stat label="CPU fan" value={fanText(l?.fan1)} sub={l ? (l.fan1 == null ? "Not reported by this laptop" : undefined) : helperNote} />
        <Stat label="GPU fan" value={fanText(l?.fan2)} sub={l ? (l.fan2 == null ? "Not reported by this laptop" : undefined) : helperNote} />
        <Stat label="Legion mode" value={thermalLabel(l?.mode)} sub={l ? "Fn+Q changes it too" : helperNote} />
        <Stat label="Windows power mode" value={info.powerMode ? MODES.find((m) => m.power === info.powerMode)?.powerLabel ?? "—" : "Custom"} sub={info.powerPlan ? `Plan: ${info.powerPlan}` : undefined} />
      </div>
      {live.error && <p className="mt-2 text-xs text-warn">{errorMessage(live.error)}</p>}
    </Panel>
  );
}

export default function PerformanceModesPage() {
  const q = useQuery({ queryKey: ["perf"], queryFn: () => invoke<PerfInfo>("get_perf"), enabled: inTauri, refetchInterval: 10_000 });
  const act = useAct();
  const info = q.data;
  const planIsBalanced = !info?.powerPlan || /balanced/i.test(info.powerPlan);

  return (
    <Page wide>
      <PageHeader
        title="Performance modes"
        description="One switch for Windows' power mode and your laptop's fan and thermal mode. Whatever you had before is put back when you quit the app."
      />
      {q.error ? (
        <ErrorState message={errorMessage(q.error)} onRetry={() => void q.refetch()} />
      ) : !info ? (
        <LoadingBlock rows={6} />
      ) : (
        <div className="space-y-4">
          <div className="grid gap-4 md:grid-cols-3">
            {MODES.map((m) => {
              const Icon = ICONS[m.id];
              const active = info.mode === m.id;
              return (
                <Panel key={m.id} title={m.label} className={cx(active && "ring-2 ring-accent")}>
                  <div className="flex items-start gap-3">
                    <Icon className="mt-0.5 size-5 text-accent" aria-hidden />
                    <p className="text-sm text-muted">{m.blurb}</p>
                  </div>
                  <ul className="mt-3 space-y-1 text-xs">
                    <li>Windows power mode: <span className="font-medium">{m.powerLabel}</span></li>
                    <li className={cx(!info.helper.installed && "text-muted")}>
                      Fans and thermal: <span className="font-medium">{info.helper.installed ? m.thermalLabel : info.helper.supported ? "needs the helper" : "not available"}</span>
                    </li>
                  </ul>
                  <Button className="mt-3 w-full" variant={active ? "ghost" : "primary"} disabled={active} onClick={() => void act(() => invoke<Issued>("prepare_perf_mode", { mode: m.id as Mode }), `Switch to ${m.label}`)}>
                    {active ? "On" : `Use ${m.label}`}
                  </Button>
                </Panel>
              );
            })}
          </div>

          {!planIsBalanced && (
            <p className="rounded-xl bg-warn/10 p-3 text-sm">
              Your power plan is <span className="font-semibold">{info.powerPlan}</span>. Windows only applies the power mode on the Balanced plan; switch plans on the Performance page if the mode seems to have no effect.
            </p>
          )}

          {info.restorePending && (
            <div className="flex flex-wrap items-center justify-between gap-2 rounded-xl bg-panel-2 p-3 text-sm">
              <span>Your original settings are saved and will be put back when you quit.</span>
              <Button size="sm" icon={<RotateCcw className="size-4" />} onClick={() => void act(() => invoke<Issued>("prepare_perf_restore"), "Restore")}>
                Restore now…
              </Button>
            </div>
          )}

          <Live info={info} />

          {info.helper.supported && (
            <Panel title="Fan and thermal control (Lenovo Legion)">
              {info.helper.installed ? (
                <div className="flex flex-wrap items-center justify-between gap-3">
                  <p className="flex items-start gap-2 text-sm text-muted">
                    <ShieldCheck className="mt-0.5 size-4 shrink-0 text-ok" aria-hidden />
                    The helper is installed. It runs only while this app asks it to and can only read fans and temperatures and switch Quiet / Balanced / Performance.
                    {info.helper.outdated && " A newer version comes with this app: reinstall it to update."}
                  </p>
                  <div className="flex gap-2">
                    {info.helper.outdated && (
                      <Button size="sm" onClick={() => void act(() => invoke<Issued>("prepare_perf_helper", { install: true }), "Reinstall")}>
                        Reinstall…
                      </Button>
                    )}
                    <Button size="sm" variant="ghost" icon={<Trash2 className="size-4" />} onClick={() => void act(() => invoke<Issued>("prepare_perf_helper", { install: false }), "Remove")}>
                      Remove helper…
                    </Button>
                  </div>
                </div>
              ) : (
                <div className="flex flex-wrap items-center justify-between gap-3">
                  <p className="flex items-start gap-2 text-sm text-muted">
                    <Fan className="mt-0.5 size-4 shrink-0" aria-hidden />
                    Your laptop's fan and thermal modes need administrator rights. Install a small helper once (one Windows prompt); after that, switching is instant and the app
                    still runs without administrator. Nothing of it runs while the app is closed.
                  </p>
                  <Button icon={<Gauge className="size-4" />} onClick={() => void act(() => invoke<Issued>("prepare_perf_helper", { install: true }), "Install")}>
                    Install helper…
                  </Button>
                </div>
              )}
            </Panel>
          )}
        </div>
      )}
    </Page>
  );
}
