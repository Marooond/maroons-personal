// Dual GPU: which screen each GPU drives, which apps use each GPU right now,
// and the per-app GPU preference (Windows Settings → Display → Graphics).
import { useMemo, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { ArrowRightLeft, Info, Monitor, Plus } from "lucide-react";
import { Page, PageHeader } from "@/components/PageHeader";
import { Button, Panel, Select, cx } from "@/components/ui";
import { ErrorState, LoadingBlock, EmptyState } from "@/components/States";
import { useTelemetry } from "@/lib/telemetry";
import { errorMessage, inTauri, invoke } from "@/lib/ipc";
import { runAction, type Issued } from "@/lib/actions";
import { toast } from "@/lib/toast";
import * as f from "@/lib/format";
import { type DualGpu, type GpuApp, type Pref, displayAdvice, displaysOf, fileName, suggestions } from "./model";

function usePrefChange() {
  const qc = useQueryClient();
  return async (changes: { app: string; pref: Pref }[]) => {
    try {
      await runAction(() => invoke<Issued>("prepare_gpu_prefs", { changes }), { confirmLabel: "Save" });
      await qc.invalidateQueries({ queryKey: ["dual-gpu"] });
    } catch (e) {
      toast.error("Could not change the GPU preference", errorMessage(e));
    }
  };
}

function GpuCards({ d }: { d: DualGpu }) {
  const gpu = useTelemetry((s) => s.sections.gpu);
  return (
    <div className="grid gap-4 md:grid-cols-2">
      {d.adapters.map((a) => {
        const live = gpu?.adapters.find((g) => g.luid === a.luid);
        const screens = displaysOf(d).filter((x) => x.adapterLuid === a.luid);
        return (
          <Panel key={a.luid} title={a.name}>
            <div className="text-xs text-muted">
              {a.slot === "highPerformance" ? "High performance: for games" : a.slot === "powerSaving" ? "Power saving: for everyday apps" : "Other GPU"}
              {a.dedicatedTotal > 0 && ` · ${f.bytes(a.dedicatedTotal)} dedicated memory`}
            </div>
            <div className="mt-2 flex items-baseline gap-4">
              <span className="num text-2xl font-semibold">{live?.utilization.value != null ? f.pct(live.utilization.value, 0) : "—"}</span>
              <span className="text-xs text-muted">{live?.dedicatedUsed.value != null ? `${f.bytes(live.dedicatedUsed.value)} memory in use` : ""}</span>
            </div>
            <ul className="mt-3 space-y-1 text-sm">
              {screens.length === 0 && <li className="text-muted">No screen is wired to this GPU.</li>}
              {screens.map((s) => (
                <li key={s.name} className="flex items-center gap-2">
                  <Monitor className="size-4 text-muted" aria-hidden />
                  {s.name} <span className="text-xs text-muted">({s.connection}{s.width ? `, ${s.width}×${s.height}` : ""}{s.refreshHz ? ` at ${Math.round(s.refreshHz)} Hz` : ""})</span>
                </li>
              ))}
            </ul>
          </Panel>
        );
      })}
    </div>
  );
}

function AppRow({ a, d, change }: { a: GpuApp; d: DualGpu; change: (c: { app: string; pref: Pref }[]) => Promise<void> }) {
  const here = d.adapters.find((x) => x.luid === a.luid);
  const target: Pref = here?.slot === "highPerformance" ? "powerSaving" : "highPerformance";
  const targetName = d.adapters.find((x) => x.slot === target)?.name;
  return (
    <li className="flex items-center justify-between gap-2 border-t border-border/60 py-1.5 text-sm">
      <span className="min-w-0 truncate" title={a.exe ?? a.name}>
        {a.name}
        {a.background && <span className="ml-1 text-xs text-muted">· {a.background}</span>}
      </span>
      <span className="flex shrink-0 items-center gap-2">
        <span className="num text-muted">{f.pct(a.util, 1)}</span>
        {a.exe && !a.isWindows && targetName && !(a.background && target === "highPerformance") && (
          <Button size="sm" variant="ghost" icon={<ArrowRightLeft className="size-3.5" />} title={`Use the ${targetName} next time it starts`} onClick={() => void change([{ app: a.exe!, pref: target }])}>
            Move
          </Button>
        )}
      </span>
    </li>
  );
}

const PREF_OPTIONS = (d: DualGpu) => {
  const n = (slot: string) => d.adapters.find((a) => a.slot === slot)?.name;
  return [
    { value: "auto", label: "Let Windows decide" },
    { value: "powerSaving", label: `Power saving${n("powerSaving") ? ` (${n("powerSaving")})` : ""}` },
    { value: "highPerformance", label: `High performance${n("highPerformance") ? ` (${n("highPerformance")})` : ""}` },
  ];
};

export default function DualGpuPage() {
  const q = useQuery({ queryKey: ["dual-gpu"], queryFn: () => invoke<DualGpu>("get_dual_gpu"), enabled: inTauri, refetchInterval: 3000 });
  const change = usePrefChange();
  const d = q.data;
  const tips = useMemo(() => (d ? suggestions(d) : null), [d]);
  const [picked, setPicked] = useState<Set<string> | null>(null);
  const chosen = picked ?? new Set((tips?.offload ?? []).map((a) => a.exe!));

  const addProgram = async (pref: Pref) => {
    const p = await openDialog({ multiple: false, filters: [{ name: "Programs", extensions: ["exe"] }] });
    if (typeof p === "string") await change([{ app: p, pref }]);
  };

  return (
    <Page wide>
      <PageHeader title="Dual GPU" description="Keep the RTX free for games: see which screen each GPU drives, which apps use each GPU, and choose the GPU per app." />
      {q.error ? (
        <ErrorState message={errorMessage(q.error)} onRetry={() => void q.refetch()} />
      ) : !d ? (
        <LoadingBlock rows={6} />
      ) : d.adapters.length < 2 ? (
        <EmptyState title="Only one GPU" body="This page is for PCs with two GPUs (usually a laptop with a GPU in the CPU and a dedicated one)." />
      ) : (
        <div className="space-y-4">
          <GpuCards d={d} />

          <Panel title="Screens and frame path">
            <ul className="space-y-2 text-sm">
              {displayAdvice(d).map((x) => (
                <li key={x.display} className={cx("rounded-xl p-3", x.direct ? "bg-ok/10" : "bg-warn/10")}>
                  <div className="font-semibold">{x.display}</div>
                  <div className="text-muted">{x.text}</div>
                </li>
              ))}
            </ul>
          </Panel>

          {tips && tips.offload.length > 0 && (
            <Panel title="Free up the RTX for games">
              <p className="mb-2 text-sm text-muted">
                These everyday apps are using the {tips.hpName} right now. On the {tips.psName} they work the same and leave the {tips.hpName}'s time and memory to your game.
              </p>
              <ul className="space-y-1">
                {tips.offload.map((a) => (
                  <li key={a.exe} className="flex items-center gap-2 text-sm">
                    <input
                      type="checkbox"
                      checked={chosen.has(a.exe!)}
                      onChange={(e) => {
                        const s = new Set(chosen);
                        if (e.target.checked) s.add(a.exe!);
                        else s.delete(a.exe!);
                        setPicked(s);
                      }}
                      aria-label={a.name}
                    />
                    {a.background ?? a.name} <span className="num text-xs text-muted">{f.pct(a.util, 1)}</span>
                  </li>
                ))}
              </ul>
              <Button className="mt-3" disabled={chosen.size === 0} onClick={() => void change([...chosen].map((app) => ({ app, pref: "powerSaving" as Pref })))}>
                Move {chosen.size} to the {tips.psName}…
              </Button>
            </Panel>
          )}

          <div className="grid gap-4 lg:grid-cols-2">
            {d.adapters.map((ad) => {
              const apps = d.apps.filter((a) => a.luid === ad.luid);
              return (
                <Panel key={ad.luid} title={`Using the ${ad.name} now`}>
                  {apps.length === 0 ? <p className="text-sm text-muted">No app is using it.</p> : <ul>{apps.slice(0, 12).map((a) => <AppRow key={`${a.luid}${a.exe ?? a.name}`} a={a} d={d} change={change} />)}</ul>}
                </Panel>
              );
            })}
          </div>

          <Panel
            title="GPU per app"
            actions={
              <div className="flex gap-2">
                <Button size="sm" icon={<Plus className="size-4" />} onClick={() => void addProgram("highPerformance")}>Add a game…</Button>
                <Button size="sm" variant="ghost" icon={<Plus className="size-4" />} onClick={() => void addProgram("powerSaving")}>Add an app…</Button>
              </div>
            }
          >
            {d.prefs.length === 0 ? (
              <p className="text-sm text-muted">No app has a GPU preference yet; Windows decides for all of them.</p>
            ) : (
              <table className="w-full text-sm">
                <caption className="sr-only">GPU preference per app</caption>
                <tbody>
                  {d.prefs.map((p) => (
                    <tr key={p.app} className="border-t border-border/60">
                      <td className="py-1.5 pr-2">
                        <div className="font-medium">{fileName(p.app)}</div>
                        <div className="truncate text-xs text-muted" title={p.app}>{p.app}</div>
                      </td>
                      <td className="w-80 py-1.5">
                        <Select label="Uses" value={p.pref} options={PREF_OPTIONS(d)} onChange={(v) => void change([{ app: p.app, pref: v as Pref }])} />
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
          </Panel>

          <Panel title="Why both GPUs can't render one game together">
            <p className="flex gap-2 text-sm text-muted">
              <Info className="mt-0.5 size-4 shrink-0" aria-hidden />
              A game draws each frame on one GPU. Splitting frames across an AMD and an NVIDIA GPU (like the old SLI/CrossFire) only works when the game is written for DirectX 12
              multi-GPU, which almost none are, and no app can switch it on from outside. What does help is above: keep the game alone on the fastest GPU, move everyday apps to the
              other one, and play on a screen with a direct path.
            </p>
          </Panel>
        </div>
      )}
    </Page>
  );
}
