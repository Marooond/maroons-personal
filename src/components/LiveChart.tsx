// High-frequency time series with uPlot. Data comes from the local metric ring
// (lib/telemetry) and the chart redraws itself without React re-rendering.
import { useEffect, useMemo, useRef, useState } from "react";
import uPlot from "uplot";
import "uplot/dist/uPlot.min.css";
import { onSeriesUpdate, series as getSeries } from "@/lib/telemetry";
import { Table2 } from "lucide-react";
import { cx } from "./ui";

export interface ChartSeries {
  key: string;
  label: string;
  /** CSS variable name or colour, e.g. "--mp-accent" or "#3B82F6". */
  color?: string;
  /** Optional per-point transform (e.g. bytes → MB). */
  scale?: number;
}

export interface StaticData {
  /** Seconds. */
  t: number[];
  values: (number | null)[][];
}

function cssColor(c: string | undefined, fallback: string): string {
  const v = c ?? fallback;
  if (v.startsWith("--")) return getComputedStyle(document.documentElement).getPropertyValue(v).trim() || "#22D3EE";
  return v;
}

function merge(keys: ChartSeries[], windowSec: number): uPlot.AlignedData {
  const now = Date.now() / 1000;
  const from = now - windowSec;
  const base = getSeries(keys[0]!.key);
  const t: number[] = [];
  for (const x of base.t) if (x >= from) t.push(x);
  const cols = keys.map((k) => {
    const s = getSeries(k.key);
    const m = new Map<number, number>();
    s.t.forEach((x, i) => m.set(Math.round(x), s.v[i]! * (k.scale ?? 1)));
    return t.map((x) => m.get(Math.round(x)) ?? null);
  });
  return [t, ...cols] as uPlot.AlignedData;
}

export function LiveChart({
  series,
  height = 120,
  windowSec = 120,
  yMax,
  format = (v) => v.toFixed(0),
  label,
  data,
  className,
  compact,
}: {
  /** Sparkline mode: no axes or grid. */
  compact?: boolean;
  series: ChartSeries[];
  height?: number;
  windowSec?: number;
  yMax?: number;
  format?: (v: number) => string;
  /** Accessible name, e.g. "CPU utilisation, last 2 minutes". */
  label: string;
  /** Static data instead of the live ring (history charts). */
  data?: StaticData;
  className?: string;
}) {
  const wrap = useRef<HTMLDivElement>(null);
  const plot = useRef<uPlot | null>(null);
  const [summary, setSummary] = useState("");
  const [showTable, setShowTable] = useState(false);
  const [tableRows, setTableRows] = useState<(number | null)[][]>([]);
  const keyStr = useMemo(() => series.map((s) => s.key).join("|"), [series]);

  useEffect(() => {
    const el = wrap.current;
    if (!el) return;
    const accent = cssColor(undefined, "--mp-accent");
    const muted = cssColor("--mp-muted", "");
    const grid = cssColor("--mp-border", "");
    const opts: uPlot.Options = {
      width: el.clientWidth || 300,
      height,
      padding: compact ? [2, 0, 2, 0] : [8, 8, 0, 0],
      cursor: { show: !compact, x: true, y: false, points: { show: false } },
      legend: { show: false },
      scales: { x: { time: true }, y: { range: (_u, _min, max) => [0, yMax ?? Math.max(max * 1.15, 1)] } },
      axes: compact ? [{ show: false }, { show: false }] : [
        { stroke: muted, grid: { stroke: grid, width: 1 }, ticks: { show: false }, size: 24, font: "11px Cascadia Mono, Consolas, monospace", values: (_u, v) => v.map((x) => new Date(x * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: data ? undefined : "2-digit" })) },
        { stroke: muted, grid: { stroke: grid, width: 1 }, ticks: { show: false }, size: 52, font: "11px Cascadia Mono, Consolas, monospace", values: (_u, v) => v.map((x) => format(x)) },
      ],
      series: [
        {},
        ...series.map((s, i) => {
          const c = cssColor(s.color, i === 0 ? "--mp-accent" : "--mp-blue");
          return {
            label: s.label,
            stroke: c,
            width: 1.75,
            fill: i === 0 ? `${c}22` : undefined,
            points: { show: false },
            spanGaps: false,
          } satisfies uPlot.Series;
        }),
      ],
    };
    void accent;
    const initial: uPlot.AlignedData = data ? ([data.t, ...data.values] as uPlot.AlignedData) : merge(series, windowSec);
    const u = new uPlot(opts, initial, el);
    plot.current = u;

    const describe = (d: uPlot.AlignedData) => {
      const parts = series.map((s, i) => {
        const vals = (d[i + 1] as (number | null)[]).filter((x): x is number => x !== null);
        if (!vals.length) return `${s.label}: no data`;
        const cur = vals[vals.length - 1]!;
        const max = Math.max(...vals);
        const avg = vals.reduce((a, b) => a + b, 0) / vals.length;
        return `${s.label}: now ${format(cur)}, average ${format(avg)}, peak ${format(max)}`;
      });
      setSummary(parts.join("; "));
    };
    describe(initial);

    let raf = 0;
    let lastDescribe = 0;
    const off = data
      ? () => {}
      : onSeriesUpdate(() => {
          cancelAnimationFrame(raf);
          raf = requestAnimationFrame(() => {
            const d = merge(series, windowSec);
            u.setData(d);
            if (Date.now() - lastDescribe > 5000) {
              lastDescribe = Date.now();
              describe(d);
              setTableRows((d[0] as number[]).slice(-10).map((t, i, arr) => [t, ...series.map((_, j) => (d[j + 1] as (number | null)[])[d[0].length - arr.length + i] ?? null)]));
            }
          });
        });
    const ro = new ResizeObserver(() => u.setSize({ width: el.clientWidth, height }));
    ro.observe(el);
    return () => {
      off();
      ro.disconnect();
      cancelAnimationFrame(raf);
      u.destroy();
      plot.current = null;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [keyStr, height, windowSec, yMax, data, compact]);

  return (
    <div className={cx("relative", className)}>
      <div ref={wrap} role="img" aria-label={`${label}. ${summary}`} style={{ height }} />
      <button
        className={cx("absolute right-0 top-0 rounded-md p-1 text-muted hover:bg-hover hover:opacity-100", compact ? "opacity-0 focus:opacity-100" : "opacity-60")}
        aria-label={showTable ? "Hide data table" : "Show data as table"}
        aria-pressed={showTable}
        onClick={() => setShowTable((v) => !v)}
      >
        <Table2 className="size-3.5" />
      </button>
      {showTable && (
        <table className="mt-2 w-full text-xs num">
          <caption className="sr-only">{label}</caption>
          <thead>
            <tr className="text-muted">
              <th className="text-left font-normal">Time</th>
              {series.map((s) => (
                <th key={s.key} className="text-right font-normal">
                  {s.label}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {(data ? data.t.slice(-10).map((t, i, a) => [t, ...data.values.map((col) => col[data.t.length - a.length + i] ?? null)]) : tableRows).map((r) => (
              <tr key={r[0]}>
                <td>{new Date((r[0] as number) * 1000).toLocaleTimeString()}</td>
                {r.slice(1).map((v, i) => (
                  <td key={i} className="text-right">
                    {v === null ? "—" : format(v)}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </div>
  );
}
