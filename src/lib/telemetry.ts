// Live telemetry: one Tauri event per backend tick. The store keeps the latest
// section per collector plus a short local ring of every metric for live charts.
// React never polls IPC for live data.
import { create } from "zustand";
import { listen } from "@tauri-apps/api/event";
import { inTauri, invoke } from "./ipc";
import type { Frame, Sections } from "./types";

const RING_MS = 10 * 60 * 1000;

export interface Series {
  t: number[]; // seconds (uPlot uses seconds)
  v: number[];
}

interface TelemetryState {
  sections: Partial<Sections>;
  errors: Record<string, string>;
  lastFrameAt: number;
  connected: boolean;
}

export const useTelemetry = create<TelemetryState>(() => ({
  sections: {},
  errors: {},
  lastFrameAt: 0,
  connected: false,
}));

/** Metric rings live outside React state; charts subscribe and redraw themselves. */
const rings = new Map<string, Series>();
const listeners = new Set<() => void>();

export function series(key: string): Series {
  return rings.get(key) ?? { t: [], v: [] };
}

export function onSeriesUpdate(fn: () => void): () => void {
  listeners.add(fn);
  return () => listeners.delete(fn);
}

export function metricKeys(): string[] {
  return [...rings.keys()];
}

export function pushMetrics(tMs: number, metrics: [string, number][]) {
  const cutoff = (tMs - RING_MS) / 1000;
  const ts = tMs / 1000;
  for (const [k, v] of metrics) {
    let s = rings.get(k);
    if (!s) {
      s = { t: [], v: [] };
      rings.set(k, s);
    }
    s.t.push(ts);
    s.v.push(v);
    let drop = 0;
    while (drop < s.t.length && s.t[drop]! < cutoff) drop++;
    if (drop > 0) {
      s.t.splice(0, drop);
      s.v.splice(0, drop);
    }
  }
}

export function applyFrame(f: Frame) {
  pushMetrics(f.t, f.metrics ?? []);
  useTelemetry.setState((s) => {
    const errors = { ...s.errors };
    for (const k of Object.keys(f.sections)) delete errors[k];
    Object.assign(errors, f.errors);
    return { sections: { ...s.sections, ...f.sections }, errors, lastFrameAt: f.t, connected: true };
  });
  for (const l of listeners) l();
}

let started = false;

/** Subscribes to the backend stream and backfills from the backend ring buffer. */
export async function startTelemetry() {
  if (started || !inTauri) return;
  started = true;
  await listen<Frame>("telemetry", (e) => applyFrame(e.payload));
  try {
    const latest = await invoke<{ sections: Partial<Sections>; errors: Record<string, string>; t: number }>("get_latest");
    useTelemetry.setState((s) => ({ sections: { ...latest.sections, ...s.sections }, errors: { ...latest.errors, ...s.errors } }));
    // Backfill the common chart keys so charts are not empty after a reload.
    const keys = ["cpu.total", "memory.usedPercent", "network.rx", "network.tx", "disk.read", "disk.write", "disk.active", "gpu.maxUtil", "gpu.maxTemp"];
    const hist = await invoke<{ series: Record<string, [number, number, number, number][]> }>("get_history", { keys, rangeMs: RING_MS });
    for (const [k, rows] of Object.entries(hist.series)) {
      if (rings.has(k) && rings.get(k)!.t.length > rows.length) continue;
      const existing = rings.get(k);
      const firstLive = existing?.t[0] ?? Infinity;
      const back = rows.filter((r) => r[0] / 1000 < firstLive);
      rings.set(k, { t: [...back.map((r) => r[0] / 1000), ...(existing?.t ?? [])], v: [...back.map((r) => r[1]), ...(existing?.v ?? [])] });
    }
    for (const l of listeners) l();
  } catch {
    /* backfill is best-effort */
  }
}

/** Test helper. */
export function resetTelemetry() {
  rings.clear();
  useTelemetry.setState({ sections: {}, errors: {}, lastFrameAt: 0, connected: false });
}
