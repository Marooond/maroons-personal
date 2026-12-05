import { useMemo, useState } from "react";
import { useSearchParams } from "react-router-dom";
import { useQuery } from "@tanstack/react-query";
import { CheckCircle2, Circle, Loader2, Play, ShieldAlert, Wifi, XCircle, Cable, ExternalLink } from "lucide-react";
import { Page, PageHeader } from "@/components/PageHeader";
import { Button, Input, Panel, TabPanel, Tabs, cx } from "@/components/ui";
import { StatusChip } from "@/components/Provenance";
import { EmptyState, ErrorState, LoadingBlock } from "@/components/States";
import { LiveChart } from "@/components/LiveChart";
import { useTelemetry } from "@/lib/telemetry";
import { errorMessage, invoke, inTauri } from "@/lib/ipc";
import { useJob } from "@/lib/jobs";
import { toast } from "@/lib/toast";
import type { Reading } from "@/lib/reading";
import * as f from "@/lib/format";

interface AdapterDetail {
  luid: string;
  name: string;
  description: string;
  kind: string;
  mac: string;
  connected: boolean;
  ipv4: string[];
  ipv6: string[];
  gateways: string[];
  dns: string[];
  dhcp: boolean;
  dhcpServer: string | null;
  linkSpeedBps: number;
  mtu: number;
}
interface WifiInfo {
  interface: string;
  connected: boolean;
  ssid: Reading<string>;
  signalQuality: number | null;
  rssiDbm: number | null;
  band: string | null;
  channel: number | null;
  phy: string | null;
  rxRateMbps: number | null;
  txRateMbps: number | null;
}

function Live() {
  const n = useTelemetry((s) => s.sections.network);
  const q = useQuery({
    queryKey: ["net-details", n?.adapters.filter((a) => a.connected).map((a) => a.luid).join()],
    queryFn: () => invoke<{ adapters: AdapterDetail[]; wifi: Reading<WifiInfo[]> }>("get_network_details"),
    enabled: inTauri,
    refetchInterval: 15_000,
  });
  if (!n) return <LoadingBlock rows={4} />;
  const physical = n.adapters;
  return (
    <div className="space-y-4">
      <Panel title={n.connected ? "Connected" : "Disconnected"} actions={<StatusChip reading={n.rxBps} />}>
        {!n.connected && (
          <div role="alert" className="mb-3 flex items-center gap-2 rounded-xl border border-warn/40 bg-warn/10 p-3 text-sm">
            <XCircle className="size-4 text-warn" aria-hidden /> No network adapter is connected. Run Diagnostics to see where it fails.
          </div>
        )}
        <div className="mb-2 flex gap-6">
          <div>
            <div className="text-xs text-muted">↓ Download</div>
            <div className="num text-2xl font-semibold">{f.rate(n.rxBps.value)}</div>
          </div>
          <div>
            <div className="text-xs text-muted">↑ Upload</div>
            <div className="num text-2xl font-semibold">{f.rate(n.txBps.value)}</div>
          </div>
        </div>
        <LiveChart series={[{ key: "network.rx", label: "Download", color: "--mp-ok" }, { key: "network.tx", label: "Upload", color: "--mp-blue" }]} height={140} format={f.rate} label="Network throughput, all adapters" />
        <p className="mt-2 flex items-center gap-1 text-xs text-muted">
          <ShieldAlert className="size-3.5 text-warn" aria-hidden /> Per-process bandwidth needs administrator (kernel network tracing); it is not estimated. See Connections for which programs have connections open.
        </p>
      </Panel>
      <div className="grid grid-cols-1 gap-4 xl:grid-cols-2">
        {physical.map((a) => {
          const d = q.data?.adapters.find((x) => x.luid === a.luid);
          const w = a.kind === "wifi" ? q.data?.wifi.value?.find((x) => x.connected) : undefined;
          const Icon = a.kind === "wifi" ? Wifi : Cable;
          return (
            <Panel
              key={a.luid}
              title={
                <span className="flex items-center gap-2">
                  <Icon className="size-4 text-muted" aria-hidden /> {a.alias}
                  <span className={cx("rounded-full px-2 text-[10px] font-semibold", a.connected ? "bg-ok/15 text-ok" : "bg-hover text-muted")}>{a.connected ? "CONNECTED" : "DISCONNECTED"}</span>
                </span>
              }
            >
              <div className="mb-2 text-xs text-muted">{a.description}</div>
              {a.connected && (
                <LiveChart compact series={[{ key: `network.adapter.${a.luid}.rx`, label: "Down", color: "--mp-ok" }, { key: `network.adapter.${a.luid}.tx`, label: "Up", color: "--mp-blue" }]} height={40} format={f.rate} label={`${a.alias} throughput`} />
              )}
              <dl className="mt-2 grid grid-cols-[120px_1fr] gap-y-1 text-xs">
                <dt className="text-muted">Now</dt>
                <dd className="num">
                  ↓ {f.rate(a.rxBps.value)} · ↑ {f.rate(a.txBps.value)}
                </dd>
                <dt className="text-muted">Link speed</dt>
                <dd>{f.bits(a.linkSpeedBps)}</dd>
                <dt className="text-muted">MAC</dt>
                <dd className="num selectable">{a.mac}</dd>
                {d && (
                  <>
                    <dt className="text-muted">IPv4</dt>
                    <dd className="num selectable">{d.ipv4.join(", ") || "—"}</dd>
                    <dt className="text-muted">IPv6</dt>
                    <dd className="num selectable truncate" title={d.ipv6.join(", ")}>
                      {d.ipv6.join(", ") || "—"}
                    </dd>
                    <dt className="text-muted">Gateway</dt>
                    <dd className="num selectable">{d.gateways.join(", ") || "—"}</dd>
                    <dt className="text-muted">DNS servers</dt>
                    <dd className="num selectable">{d.dns.join(", ") || "—"}</dd>
                    <dt className="text-muted">DHCP</dt>
                    <dd>{d.dhcp ? `On${d.dhcpServer ? ` (server ${d.dhcpServer})` : ""}` : "Off (static)"}</dd>
                  </>
                )}
                {w && (
                  <>
                    <dt className="text-muted">Network (SSID)</dt>
                    <dd className="flex items-center gap-2">
                      {w.ssid.value ?? <span className="text-muted">{w.ssid.note}</span>} <StatusChip reading={w.ssid} />
                    </dd>
                    <dt className="text-muted">Signal</dt>
                    <dd>
                      {w.signalQuality ?? "—"}%{w.rssiDbm != null && ` (${w.rssiDbm} dBm)`}
                    </dd>
                    <dt className="text-muted">Band / channel</dt>
                    <dd>
                      {w.band ?? "—"} · channel {w.channel ?? "—"}
                    </dd>
                    <dt className="text-muted">Standard</dt>
                    <dd>{w.phy ?? "—"}</dd>
                    <dt className="text-muted">Rate</dt>
                    <dd className="num">
                      ↓ {w.rxRateMbps ?? "—"} / ↑ {w.txRateMbps ?? "—"} Mbps
                    </dd>
                  </>
                )}
              </dl>
            </Panel>
          );
        })}
      </div>
    </div>
  );
}

interface Step {
  name: string;
  ok: boolean | null;
  detail: string;
  explanation: string | null;
}

function Diagnostics() {
  const [host, setHost] = useState("example.com");
  const [jobId, setJobId] = useState<string | null>(null);
  const job = useJob<{ steps: Step[]; failurePoint: string | null }, { steps: Step[] }>(jobId);
  const [tool, setTool] = useState<{ kind: "ping" | "traceroute"; id: string } | null>(null);
  const toolJob = useJob<Record<string, unknown>>(tool?.id ?? null);
  const run = async () => {
    try {
      setJobId(await invoke<string>("start_diagnostics", { host }));
    } catch (e) {
      toast.error("Can't run diagnostics", errorMessage(e));
    }
  };
  const runTool = async (kind: "ping" | "traceroute") => {
    try {
      const id = await invoke<string>(kind === "ping" ? "start_ping" : "start_traceroute", kind === "ping" ? { host, count: 10 } : { host });
      setTool({ kind, id });
    } catch (e) {
      toast.error("Can't run", errorMessage(e));
    }
  };
  const steps = job.state === "done" ? job.result.steps : job.state === "running" ? job.progress?.steps ?? [] : [];
  const failure = job.state === "done" ? job.result.failurePoint : null;
  return (
    <div className="space-y-4">
      <Panel>
        <div className="flex flex-wrap items-end gap-2">
          <Input label="Host to test" value={host} onChange={(e) => setHost(e.target.value)} className="w-72" />
          <Button variant="primary" onClick={run} loading={job.state === "running"} icon={<Play className="size-4" />}>
            Run diagnostics
          </Button>
          <Button onClick={() => runTool("ping")}>Ping ×10</Button>
          <Button onClick={() => runTool("traceroute")}>Traceroute</Button>
          <div className="flex-1" />
          <Button variant="ghost" onClick={() => invoke("open_settings_page", { page: "ms-settings:network-status" })} icon={<ExternalLink className="size-3.5" />}>
            Windows network settings
          </Button>
        </div>
        <p className="mt-2 text-xs text-muted">
          Sends traffic only when you click: ICMP ping to your router and to 1.1.1.1 (Cloudflare), a DNS lookup and a TCP connection to the host you enter. Listed in docs/PRIVACY.md.
        </p>
      </Panel>
      {steps.length > 0 && (
        <Panel title={failure ? `Fails at: ${failure}` : job.state === "done" ? "All checks passed" : "Running…"}>
          <ol className="space-y-2">
            {steps.map((s) => (
              <li key={s.name} className={cx("flex gap-3 rounded-xl border p-3", s.ok === false ? "border-crit/50 bg-crit/5" : "border-border")}>
                {s.ok === true ? <CheckCircle2 className="mt-0.5 size-4 text-ok" aria-label="Passed" /> : s.ok === false ? <XCircle className="mt-0.5 size-4 text-crit" aria-label="Failed" /> : <Circle className="mt-0.5 size-4 text-muted" />}
                <div>
                  <div className="text-sm font-semibold">{s.name}</div>
                  <div className="num text-xs text-muted selectable">{s.detail}</div>
                  {s.explanation && <div className="mt-1 text-xs">{s.explanation}</div>}
                </div>
              </li>
            ))}
            {job.state === "running" && (
              <li className="flex items-center gap-2 text-sm text-muted">
                <Loader2 className="size-4 animate-spin" aria-hidden /> Next check…
              </li>
            )}
          </ol>
        </Panel>
      )}
      {tool && (
        <Panel title={tool.kind === "ping" ? `Ping ${host}` : `Traceroute to ${host}`}>
          {toolJob.state === "running" && <LoadingBlock rows={2} />}
          {toolJob.state === "failed" && <ErrorState message={toolJob.error} />}
          {toolJob.state === "done" && tool.kind === "ping" && <PingView r={toolJob.result} />}
          {toolJob.state === "done" && tool.kind === "traceroute" && <TraceView r={toolJob.result} />}
        </Panel>
      )}
    </div>
  );
}

function PingView({ r }: { r: Record<string, unknown> }) {
  const n = (k: string) => (typeof r[k] === "number" ? (r[k] as number) : null);
  return (
    <dl className="grid grid-cols-4 gap-3 text-sm">
      {[
        ["Address", String(r.address ?? "—")],
        ["Received", `${n("received")} / ${n("sent")}`],
        ["Loss", f.pct(n("lossPercent"))],
        ["Average", n("avgMs") == null ? "—" : `${n("avgMs")!.toFixed(1)} ms`],
        ["Min / max", n("minMs") == null ? "—" : `${n("minMs")} / ${n("maxMs")} ms`],
        ["Jitter", n("jitterMs") == null ? "—" : `${n("jitterMs")!.toFixed(1)} ms`],
        ["Error", String(r.error ?? "none")],
      ].map(([k, v]) => (
        <div key={k}>
          <dt className="text-xs text-muted">{k}</dt>
          <dd className="num">{v}</dd>
        </div>
      ))}
    </dl>
  );
}

function TraceView({ r }: { r: Record<string, unknown> }) {
  const hops = (r.hops as { ttl: number; address: string | null; rttMs: number | null; status: string }[]) ?? [];
  return (
    <table className="w-full text-sm">
      <thead className="text-left text-xs text-muted">
        <tr>
          <th className="font-normal">Hop</th>
          <th className="font-normal">Address</th>
          <th className="text-right font-normal">Time</th>
          <th className="pl-3 font-normal">Status</th>
        </tr>
      </thead>
      <tbody>
        {hops.map((h) => (
          <tr key={h.ttl} className="border-t border-border/60">
            <td className="num py-1">{h.ttl}</td>
            <td className="num selectable">{h.address ?? "*"}</td>
            <td className="num text-right">{h.rttMs == null ? "*" : `${h.rttMs} ms`}</td>
            <td className="pl-3 text-xs text-muted">{h.status}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

function Bandwidth() {
  const q = useQuery({ queryKey: ["bandwidth"], queryFn: () => invoke<{ adapters: { luid: string; name: string; hourly: [number, number, number][]; daily: [number, number, number][] }[]; note: string }>("get_bandwidth_totals"), enabled: inTauri, refetchInterval: 60_000 });
  if (q.isLoading) return <LoadingBlock rows={4} />;
  if (q.error) return <ErrorState message={errorMessage(q.error)} onRetry={() => q.refetch()} />;
  const adapters = (q.data?.adapters ?? []).filter((a) => a.hourly.some((h) => h[1] + h[2] > 0) || a.daily.some((d) => d[1] + d[2] > 0));
  if (!adapters.length) return <EmptyState title="No bandwidth history yet" body={q.data?.note} />;
  return (
    <div className="space-y-4">
      <p className="text-xs text-muted">{q.data?.note}</p>
      {adapters.map((a) => {
        const today = a.hourly.filter((h) => new Date(h[0]).toDateString() === new Date().toDateString()).reduce((s, h) => [s[0]! + h[1], s[1]! + h[2]], [0, 0]);
        const month = a.daily.filter((d) => new Date(d[0]).getMonth() === new Date().getMonth()).reduce((s, h) => [s[0]! + h[1], s[1]! + h[2]], [0, 0]);
        const maxH = Math.max(1, ...a.hourly.map((h) => h[1] + h[2]));
        return (
          <Panel key={a.luid} title={a.name}>
            <div className="mb-3 grid grid-cols-2 gap-4 text-sm">
              <div>
                <div className="text-xs text-muted">Today</div>
                <div className="num">
                  ↓ {f.bytes(today[0])} · ↑ {f.bytes(today[1])}
                </div>
              </div>
              <div>
                <div className="text-xs text-muted">This month (recorded)</div>
                <div className="num">
                  ↓ {f.bytes(month[0])} · ↑ {f.bytes(month[1])}
                </div>
              </div>
            </div>
            <div className="text-xs text-muted">Last 24 hours, per hour</div>
            <div className="mt-1 flex h-24 items-end gap-0.5" role="img" aria-label={`Hourly traffic for ${a.name}`}>
              {a.hourly.map((h) => (
                <div key={h[0]} className="flex-1 rounded-t bg-accent/70" style={{ height: `${((h[1] + h[2]) / maxH) * 100}%` }} title={`${new Date(h[0]).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}: ↓ ${f.bytes(h[1])} ↑ ${f.bytes(h[2])}`} />
              ))}
            </div>
            <table className="mt-3 w-full text-xs">
              <caption className="sr-only">Daily totals for {a.name}</caption>
              <thead className="text-left text-muted">
                <tr>
                  <th className="font-normal">Day</th>
                  <th className="text-right font-normal">Download</th>
                  <th className="text-right font-normal">Upload</th>
                </tr>
              </thead>
              <tbody>
                {a.daily
                  .slice()
                  .reverse()
                  .slice(0, 14)
                  .map((d) => (
                    <tr key={d[0]} className="border-t border-border/60">
                      <td className="py-0.5">{new Date(d[0]).toLocaleDateString()}</td>
                      <td className="num text-right">{f.bytes(d[1])}</td>
                      <td className="num text-right">{f.bytes(d[2])}</td>
                    </tr>
                  ))}
              </tbody>
            </table>
          </Panel>
        );
      })}
    </div>
  );
}

interface Conn {
  protocol: string;
  local: string;
  localPort: number;
  remote: string | null;
  remotePort: number | null;
  state: string;
  pid: number;
  process: string | null;
}

function Connections() {
  const q = useQuery({ queryKey: ["connections"], queryFn: () => invoke<Conn[]>("get_connections"), enabled: inTauri, refetchInterval: 5_000 });
  const [search, setSearch] = useState("");
  const [onlyEst, setOnlyEst] = useState(true);
  const rows = useMemo(
    () =>
      (q.data ?? [])
        .filter((c) => !onlyEst || c.state === "Established")
        .filter((c) => !search || `${c.process} ${c.remote} ${c.local} ${c.pid} ${c.localPort} ${c.remotePort}`.toLowerCase().includes(search.toLowerCase()))
        .sort((a, b) => (a.process ?? "").localeCompare(b.process ?? "")),
    [q.data, search, onlyEst],
  );
  if (q.isLoading) return <LoadingBlock rows={6} />;
  if (q.error) return <ErrorState message={errorMessage(q.error)} onRetry={() => q.refetch()} />;
  return (
    <Panel title={`${rows.length} connections`} actions={<span className="text-xs text-muted">Source: GetExtendedTcpTable / GetExtendedUdpTable</span>}>
      <div className="mb-3 flex items-center gap-3">
        <Input data-page-search placeholder="Filter by program, address or port" value={search} onChange={(e) => setSearch(e.target.value)} className="w-80" />
        <label className="flex items-center gap-2 text-xs">
          <input type="checkbox" checked={onlyEst} onChange={(e) => setOnlyEst(e.target.checked)} /> Established only
        </label>
      </div>
      <table className="w-full text-xs">
        <thead className="text-left text-muted">
          <tr>
            <th className="py-1 font-normal">Program</th>
            <th className="font-normal">Proto</th>
            <th className="font-normal">Local</th>
            <th className="font-normal">Remote</th>
            <th className="font-normal">State</th>
          </tr>
        </thead>
        <tbody>
          {rows.slice(0, 500).map((c, i) => (
            <tr key={i} className="border-t border-border/60">
              <td className="py-1">
                {c.process ?? "?"} <span className="num text-muted">({c.pid})</span>
              </td>
              <td>{c.protocol}</td>
              <td className="num selectable">
                {c.local}:{c.localPort}
              </td>
              <td className="num selectable">{c.remote ? `${c.remote}:${c.remotePort}` : "—"}</td>
              <td>{c.state}</td>
            </tr>
          ))}
        </tbody>
      </table>
      <p className="mt-2 text-xs text-muted">This shows which programs have connections open. It does not show traffic content, and this app does not identify other devices on your network.</p>
    </Panel>
  );
}

export default function NetworkPage() {
  const [params, setParams] = useSearchParams();
  const tab = params.get("tab") ?? "live";
  return (
    <Page>
      <PageHeader title="Network" description="Live traffic per adapter, adapter details, step-by-step diagnostics, history and connections." />
      <Tabs
        value={tab}
        onChange={(v) => setParams({ tab: v }, { replace: true })}
        tabs={[
          { value: "live", label: "Adapters" },
          { value: "diagnostics", label: "Diagnostics" },
          { value: "history", label: "Usage history" },
          { value: "connections", label: "Connections" },
        ]}
      >
        <TabPanel value="live">
          <Live />
        </TabPanel>
        <TabPanel value="diagnostics">
          <Diagnostics />
        </TabPanel>
        <TabPanel value="history">
          <Bandwidth />
        </TabPanel>
        <TabPanel value="connections">
          <Connections />
        </TabPanel>
      </Tabs>
    </Page>
  );
}
