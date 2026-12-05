import { useMemo, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { save } from "@tauri-apps/plugin-dialog";
import { FileDown, FolderOpen } from "lucide-react";
import { Page, PageHeader } from "@/components/PageHeader";
import { Button, Panel, Select, Toggle } from "@/components/ui";
import { ErrorState, LoadingBlock, EmptyState } from "@/components/States";
import { LiveChart } from "@/components/LiveChart";
import { errorMessage, invoke, inTauri } from "@/lib/ipc";
import { toast } from "@/lib/toast";
import * as f from "@/lib/format";

type Block =
  | { type: "kv"; title: string; rows: [string, string][] }
  | { type: "table"; title: string; columns: string[]; rows: string[][] }
  | { type: "chart"; title: string; unit: string; series: { label: string; points: [number, number][] }[] }
  | { type: "note"; text: string };

interface Report {
  kind: string;
  title: string;
  machine: string;
  generatedAt: number;
  rangeFrom: number | null;
  rangeTo: number | null;
  blocks: Block[];
}

const KINDS = [
  { value: "performance", label: "Performance" },
  { value: "health", label: "System health" },
  { value: "hardware", label: "Hardware summary" },
  { value: "storage", label: "Storage" },
  { value: "network", label: "Network usage" },
  { value: "games", label: "Game sessions" },
  { value: "automation", label: "Automation history" },
];

const RANGES = [
  { value: String(3_600_000), label: "Last hour" },
  { value: String(86_400_000), label: "Last 24 hours" },
  { value: String(7 * 86_400_000), label: "Last 7 days" },
  { value: String(30 * 86_400_000), label: "Last 30 days" },
];

function ChartBlock({ b }: { b: Extract<Block, { type: "chart" }> }) {
  const data = useMemo(() => {
    // Align series on the first series' timestamps.
    const t = b.series[0]?.points.map((p) => p[0] / 1000) ?? [];
    const values = b.series.map((s) => {
      const m = new Map(s.points.map((p) => [Math.round(p[0] / 1000), p[1]]));
      return t.map((x) => m.get(Math.round(x)) ?? null);
    });
    return { t, values };
  }, [b]);
  if (!data.t.length) return <p className="text-xs text-muted">No data recorded in this range.</p>;
  const fmt = (v: number) => `${v.toFixed(0)}${b.unit}`;
  return <LiveChart data={data} series={b.series.map((s, i) => ({ key: `${b.title}:${s.label}`, label: s.label, color: ["--mp-accent", "--mp-blue", "--mp-ok", "--mp-warn"][i % 4] }))} height={180} yMax={b.unit === "%" ? 100 : undefined} format={fmt} label={b.title} />;
}

export default function ReportsPage() {
  const [kind, setKind] = useState("performance");
  const [range, setRange] = useState(String(86_400_000));
  const [redact, setRedact] = useState(true);
  const [busy, setBusy] = useState(false);
  const q = useQuery({ queryKey: ["report", kind, range, redact], queryFn: () => invoke<Report>("build_report", { kind, rangeMs: Number(range), redact }), enabled: inTauri });
  const exportAs = async (format: "csv" | "pdf") => {
    const date = new Date().toISOString().slice(0, 10);
    const path = await save({ defaultPath: `${kind}-report-${date}.${format}`, filters: [{ name: format.toUpperCase(), extensions: [format] }] });
    if (!path) return;
    setBusy(true);
    try {
      const p = await invoke<string>("export_report", { kind, rangeMs: Number(range), redact, format, path });
      toast.success(`Saved ${format.toUpperCase()}`, p);
    } catch (e) {
      toast.error("Export failed", errorMessage(e));
    } finally {
      setBusy(false);
    }
  };
  const r = q.data;
  return (
    <Page>
      <PageHeader
        title="Reports"
        description="Built from data recorded on this PC. Preview here, then export as CSV (one tidy table, opens in Excel) or PDF (vector charts and tables)."
        actions={
          <Button variant="ghost" onClick={() => invoke("open_reports_folder")} icon={<FolderOpen className="size-4" />}>
            Scheduled reports folder
          </Button>
        }
      />
      <Panel className="mb-4">
        <div className="flex flex-wrap items-end gap-3">
          <Select label="Report" value={kind} onChange={setKind} options={KINDS} className="w-56" />
          <Select label="Range" value={range} onChange={setRange} options={RANGES} className="w-44" />
          <div className="w-64">
            <Toggle label="Hide this PC's name" checked={redact} onChange={setRedact} />
          </div>
          <div className="flex-1" />
          <Button onClick={() => exportAs("csv")} loading={busy} disabled={!r} icon={<FileDown className="size-4" />}>
            Export CSV
          </Button>
          <Button variant="primary" onClick={() => exportAs("pdf")} loading={busy} disabled={!r} icon={<FileDown className="size-4" />}>
            Export PDF
          </Button>
        </div>
        <p className="mt-2 text-xs text-muted">Reports can also be generated on a schedule from Automation (saved to Documents\Maroon's Personal Reports).</p>
      </Panel>
      {q.isLoading ? (
        <LoadingBlock rows={8} label="Building report" />
      ) : q.error ? (
        <ErrorState message={errorMessage(q.error)} onRetry={() => q.refetch()} />
      ) : !r ? (
        <EmptyState title="Reports need the desktop app" />
      ) : (
        <article aria-label={`${r.title} report preview`} className="space-y-4">
          <div>
            <h2 className="text-lg font-semibold">{r.title}</h2>
            <p className="text-xs text-muted">
              Machine: {r.machine} · Generated {f.dateTime(r.generatedAt)}
              {r.rangeFrom && r.rangeTo && ` · ${f.dateTime(r.rangeFrom)} – ${f.dateTime(r.rangeTo)}`}
            </p>
          </div>
          {r.blocks.map((b, i) =>
            b.type === "note" ? (
              <p key={i} className="text-xs text-muted">
                {b.text}
              </p>
            ) : (
              <Panel key={i} title={b.title}>
                {b.type === "kv" && (
                  <dl className="grid grid-cols-[minmax(220px,auto)_1fr] gap-y-1 text-sm">
                    {b.rows.map(([k, v]) => (
                      <div key={k} className="contents">
                        <dt className="text-muted">{k}</dt>
                        <dd className="num">{v}</dd>
                      </div>
                    ))}
                  </dl>
                )}
                {b.type === "table" &&
                  (b.rows.length === 0 ? (
                    <p className="text-xs text-muted">Nothing in this range.</p>
                  ) : (
                    <table className="w-full text-xs">
                      <thead className="text-left text-muted">
                        <tr>
                          {b.columns.map((c) => (
                            <th key={c} className="py-1 font-normal">
                              {c}
                            </th>
                          ))}
                        </tr>
                      </thead>
                      <tbody>
                        {b.rows.slice(0, 500).map((row, j) => (
                          <tr key={j} className="border-t border-border/60">
                            {row.map((c, k) => (
                              <td key={k} className="selectable py-1 pr-2">
                                {c}
                              </td>
                            ))}
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  ))}
                {b.type === "chart" && <ChartBlock b={b} />}
              </Panel>
            ),
          )}
        </article>
      )}
    </Page>
  );
}
