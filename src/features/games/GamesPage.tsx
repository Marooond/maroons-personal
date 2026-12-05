import { useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { Gamepad2, Layers, Play, Plus, RefreshCw, Trash2 } from "lucide-react";
import { Page, PageHeader } from "@/components/PageHeader";
import { Button, Input, Panel, Select, Toggle, cx } from "@/components/ui";
import { EmptyState, ErrorState, LoadingBlock } from "@/components/States";
import { errorMessage, invoke, inTauri } from "@/lib/ipc";
import { useSettings } from "@/lib/settings";
import { toast } from "@/lib/toast";
import * as f from "@/lib/format";

interface Game {
  id: string;
  name: string;
  store: string;
  installDir: string | null;
  sizeBytes: number | null;
  lastPlayed: number | null;
  playSecs: number;
  lastSession: number | null;
  sessions: number;
  running: boolean;
  profileId: string | null;
  track: boolean;
  hasArt: boolean;
}
interface GamesView {
  games: Game[];
  stores: { store: string; detected: number; note: string | null }[];
  presentMon: { installed: boolean; path: string | null; inPerformanceLogUsers: boolean; note: string };
}
interface Session {
  id: number;
  gameId: string;
  startedAt: number;
  endedAt: number | null;
  stats: { name: string; durationSecs: number; avgCpu: number | null; peakCpu: number; avgGpu: number | null; peakGpu: number; peakGpuTemp: number | null; peakGameMemory: number; fpsNote: string };
}

function Art({ g }: { g: Game }) {
  const q = useQuery({ queryKey: ["art", g.id], queryFn: () => invoke<string | null>("get_game_art", { id: g.id }), enabled: inTauri && g.hasArt, staleTime: Infinity });
  return q.data ? (
    <img src={q.data} alt="" className="h-36 w-full rounded-t-[14px] object-cover" />
  ) : (
    <div className="grid h-36 w-full place-items-center rounded-t-[14px] bg-panel-2 text-muted" aria-hidden>
      <Gamepad2 className="size-10" />
    </div>
  );
}

export default function GamesPage() {
  const qc = useQueryClient();
  const [refresh, setRefresh] = useState(true);
  const q = useQuery({ queryKey: ["games"], queryFn: () => invoke<GamesView>("get_games", { refresh }), enabled: inTauri, refetchInterval: 15_000 });
  const profiles = useQuery({ queryKey: ["profiles"], queryFn: () => invoke<{ profiles: { id: string; name: string }[] }>("list_profiles"), enabled: inTauri });
  const sessions = useQuery({ queryKey: ["game-sessions"], queryFn: () => invoke<Session[]>("get_game_sessions", { id: null }), enabled: inTauri, refetchInterval: 15_000 });
  const settings = useSettings((s) => s.settings);
  const update = useSettings((s) => s.update);
  const [adding, setAdding] = useState(false);
  const [m, setM] = useState({ name: "", exe: "", args: "" });
  const [overlayOn, setOverlayOn] = useState(false);

  const launch = (g: Game) =>
    invoke("launch_game", { id: g.id })
      .then(() => toast.success(`Launching ${g.name}`, "A session starts when the game's process appears."))
      .catch((e) => toast.error("Can't launch", errorMessage(e)));
  const setProfile = (g: Game, v: string) => invoke("set_game_profile", { id: g.id, profileId: v || null }).then(() => qc.invalidateQueries({ queryKey: ["games"] }));
  const addManual = async () => {
    try {
      await invoke("add_manual_game", m);
      setM({ name: "", exe: "", args: "" });
      setAdding(false);
      setRefresh(false);
      qc.invalidateQueries({ queryKey: ["games"] });
    } catch (e) {
      toast.error("Not added", errorMessage(e));
    }
  };
  const pickExe = async () => {
    const p = await openDialog({ multiple: false, filters: [{ name: "Programs", extensions: ["exe"] }] });
    if (typeof p === "string") setM((x) => ({ ...x, exe: p, name: x.name || p.split("\\").pop()!.replace(/\.exe$/i, "") }));
  };
  const toggleOverlay = async (v: boolean) => {
    try {
      await invoke("set_overlay_visible", { visible: v });
      setOverlayOn(v);
    } catch (e) {
      toast.error("Overlay", errorMessage(e));
    }
  };

  return (
    <Page>
      <PageHeader
        title="Game Centre"
        description="Games found in your launchers' local data. Launch, track sessions and switch a profile while you play. This app never injects into games, hooks DirectX or reads game memory."
        actions={
          <>
            <Button onClick={() => (setRefresh(true), qc.invalidateQueries({ queryKey: ["games"] }))} icon={<RefreshCw className="size-4" />}>
              Detect again
            </Button>
            <Button variant="primary" onClick={() => setAdding((a) => !a)} icon={<Plus className="size-4" />}>
              Add a game
            </Button>
          </>
        }
      />
      {adding && (
        <Panel title="Add a game manually" className="mb-4">
          <div className="flex flex-wrap items-end gap-2">
            <Input label="Name" value={m.name} onChange={(e) => setM({ ...m, name: e.target.value })} className="w-56" />
            <Input label="Program (.exe)" value={m.exe} onChange={(e) => setM({ ...m, exe: e.target.value })} className="w-96" />
            <Button onClick={pickExe}>Browse…</Button>
            <Input label="Arguments (optional)" value={m.args} onChange={(e) => setM({ ...m, args: e.target.value })} className="w-56" />
            <Button variant="primary" disabled={!m.name || !m.exe} onClick={addManual}>
              Add
            </Button>
          </div>
        </Panel>
      )}
      {q.isLoading ? (
        <LoadingBlock rows={6} label="Detecting games" />
      ) : q.error ? (
        <ErrorState message={errorMessage(q.error)} onRetry={() => q.refetch()} />
      ) : (
        <>
          {q.data!.games.length === 0 ? (
            <EmptyState title="No games found" body="Install a game through Steam, Epic, GOG, Ubisoft, Riot or the Xbox app, or add one manually." />
          ) : (
            <div className="grid grid-cols-[repeat(auto-fill,minmax(230px,1fr))] gap-4">
              {q.data!.games.map((g) => (
                <article key={g.id} className={cx("overflow-hidden rounded-[14px] border bg-panel", g.running ? "border-ok" : "border-border")}>
                  <Art g={g} />
                  <div className="space-y-2 p-3">
                    <div>
                      <h2 className="truncate text-sm font-semibold" title={g.name}>
                        {g.name}
                      </h2>
                      <div className="text-xs text-muted">
                        {g.store}
                        {g.running && <span className="ml-2 font-semibold text-ok">● Playing</span>}
                      </div>
                    </div>
                    <div className="text-xs text-muted">
                      {g.sessions > 0 ? `${f.duration(g.playSecs)} tracked in ${g.sessions} session${g.sessions === 1 ? "" : "s"}` : "No sessions tracked yet"}
                      {g.lastPlayed && <div>Steam last played {f.dateTime(g.lastPlayed)}</div>}
                    </div>
                    <Select label="Profile while playing" value={g.profileId ?? ""} onChange={(v) => setProfile(g, v)} options={[{ value: "", label: "None" }, ...(profiles.data?.profiles ?? []).map((p) => ({ value: p.id, label: p.name }))]} />
                    <label className="flex items-center gap-2 text-xs text-muted">
                      <input type="checkbox" checked={g.track} onChange={(e) => invoke("set_game_tracking", { id: g.id, track: e.target.checked }).then(() => qc.invalidateQueries({ queryKey: ["games"] }))} />
                      Track play sessions
                    </label>
                    <div className="flex gap-2">
                      <Button size="sm" variant="primary" aria-label={`Launch ${g.name}`} onClick={() => launch(g)} icon={<Play className="size-3.5" />}>
                        Launch
                      </Button>
                      {g.id.startsWith("manual:") && (
                        <Button size="sm" variant="ghost" aria-label={`Remove ${g.name}`} onClick={() => invoke("remove_manual_game", { id: g.id }).then(() => qc.invalidateQueries({ queryKey: ["games"] }))} icon={<Trash2 className="size-3.5" />} />
                      )}
                    </div>
                  </div>
                </article>
              ))}
            </div>
          )}
          <div className="mt-6 grid grid-cols-1 gap-4 xl:grid-cols-2">
            <Panel title="Overlay" actions={<Layers className="size-4 text-muted" aria-hidden />}>
              <p className="mb-2 text-xs text-muted">A small always-on-top, click-through window with live stats. It works over windowed and borderless games, not exclusive fullscreen.</p>
              <Toggle label="Enable overlay hotkey" description={`Press ${settings.overlay.hotkey} in any app to show or hide it. Off by default.`} checked={settings.overlay.enabled} onChange={(v) => update({ overlay: { ...settings.overlay, enabled: v } })} />
              <Toggle label="Show the overlay now" checked={overlayOn} onChange={toggleOverlay} />
              <p className="mt-2 text-xs text-muted">
                FPS: {q.data!.presentMon.installed ? `PresentMon found at ${q.data!.presentMon.path} (integration pending)` : "N/A. Needs Intel PresentMon, which is not installed."}
                {q.data!.presentMon.inPerformanceLogUsers && " Your account is in Performance Log Users, so PresentMon would not need admin."}
              </p>
            </Panel>
            <Panel title="Detected stores">
              <ul className="space-y-1 text-xs">
                {q.data!.stores.map((s) => (
                  <li key={s.store} className="flex justify-between gap-3">
                    <span>{s.store}</span>
                    <span className="text-right text-muted">
                      {s.detected} {s.note && `· ${s.note}`}
                    </span>
                  </li>
                ))}
                {q.data!.stores.length === 0 && <li className="text-muted">Detecting…</li>}
              </ul>
            </Panel>
          </div>
          <Panel title="Recent sessions" className="mt-4">
            {sessions.data?.length ? (
              <table className="w-full text-xs">
                <thead className="text-left text-muted">
                  <tr>
                    <th className="py-1 font-normal">Game</th>
                    <th className="font-normal">Started</th>
                    <th className="text-right font-normal">Played</th>
                    <th className="text-right font-normal">CPU avg / peak</th>
                    <th className="text-right font-normal">GPU avg / peak</th>
                    <th className="text-right font-normal">GPU temp peak</th>
                    <th className="text-right font-normal">Game memory peak</th>
                    <th className="text-right font-normal">FPS</th>
                  </tr>
                </thead>
                <tbody>
                  {sessions.data.map((s) => (
                    <tr key={s.id} className="border-t border-border/60">
                      <td className="py-1">{s.stats.name}</td>
                      <td>{f.dateTime(s.startedAt)}</td>
                      <td className="num text-right">{f.duration(s.stats.durationSecs)}</td>
                      <td className="num text-right">
                        {f.pct(s.stats.avgCpu)} / {f.pct(s.stats.peakCpu)}
                      </td>
                      <td className="num text-right">
                        {f.pct(s.stats.avgGpu)} / {f.pct(s.stats.peakGpu)}
                      </td>
                      <td className="num text-right">{f.temp(s.stats.peakGpuTemp)}</td>
                      <td className="num text-right">{f.bytes(s.stats.peakGameMemory)}</td>
                      <td className="text-right text-muted" title={s.stats.fpsNote}>
                        N/A
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            ) : (
              <EmptyState title="No sessions yet" body="Start a detected game (from here or its launcher) and a session is recorded automatically." />
            )}
          </Panel>
        </>
      )}
    </Page>
  );
}
