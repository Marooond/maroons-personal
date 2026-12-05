// Transparent health summary: a list of named checks, each with its rule and
// the evidence. No hidden score.
import type { Sections } from "@/lib/types";
import type { Series } from "@/lib/telemetry";
import * as f from "@/lib/format";

export type CheckLevel = "ok" | "warn" | "crit" | "info" | "unknown";

export interface HealthCheck {
  id: string;
  level: CheckLevel;
  title: string;
  evidence: string;
  rule: string;
}

/** Mean of the last `secs` seconds of a series, or null when there is not enough data. */
export function sustained(s: Series | undefined, secs: number, nowSec = Date.now() / 1000): { min: number; avg: number } | null {
  if (!s || s.t.length === 0) return null;
  const from = nowSec - secs;
  const vals: number[] = [];
  for (let i = 0; i < s.t.length; i++) if (s.t[i]! >= from) vals.push(s.v[i]!);
  // Need data covering most of the window to call it "sustained".
  const first = s.t.find((t) => t >= from);
  if (vals.length < 3 || first === undefined || nowSec - first < secs * 0.8) return null;
  return { min: Math.min(...vals), avg: vals.reduce((a, b) => a + b, 0) / vals.length };
}

export function healthChecks(s: Partial<Sections>, errors: Record<string, string>, getSeries: (k: string) => Series, nowSec = Date.now() / 1000): HealthCheck[] {
  const out: HealthCheck[] = [];

  // Storage
  for (const v of s.disk?.volumes.value ?? []) {
    const level: CheckLevel = v.usedPercent >= 95 ? "crit" : v.usedPercent >= 90 ? "warn" : "ok";
    out.push({
      id: `vol-${v.root}`,
      level,
      title: `${v.root.replace("\\", "")} ${v.usedPercent.toFixed(0)}% full`,
      evidence: `${f.bytes(v.free)} free of ${f.bytes(v.total)}`,
      rule: "Warn at 90% used, critical at 95%",
    });
  }

  // Memory: commit charge is what runs out, not "used" RAM.
  const m = s.memory;
  if (m?.commitPercent.value != null) {
    const c = m.commitPercent.value;
    out.push({
      id: "commit",
      level: c >= 95 ? "crit" : c >= 85 ? "warn" : "ok",
      title: `Memory commit ${c.toFixed(0)}% of limit`,
      evidence: `${f.bytes(m.commitTotal.value)} committed of ${f.bytes(m.commitLimit.value)} (RAM + page file)`,
      rule: "Warn at 85% of the commit limit, critical at 95%",
    });
  }
  if (m?.available.value != null && m.total.value) {
    const pctAvail = (m.available.value / m.total.value) * 100;
    // Same verdict as the Memory page (backend pressure rules), so the two never disagree.
    const p = m.pressure?.level;
    out.push({
      id: "available",
      level: p === "short" ? "crit" : p === "tight" ? "warn" : p === "enough" ? "ok" : pctAvail < 5 ? "warn" : "ok",
      title: `${f.bytes(m.available.value)} RAM available`,
      evidence: `${pctAvail.toFixed(0)}% of ${f.bytes(m.total.value)} is free or standby cache${p && p !== "enough" ? ` · memory is ${p === "short" ? "short" : "getting tight"}` : ""}`,
      rule: "Memory page rules: tight below 15% available or 85% commit; short when nearly out and paging hard",
    });
  }

  // CPU sustained load
  const cpu = sustained(getSeries("cpu.total"), 30, nowSec);
  if (cpu) {
    out.push({
      id: "cpu-load",
      level: cpu.min >= 95 ? "warn" : "ok",
      title: cpu.min >= 95 ? `CPU above 95% for 30 s` : `CPU averaging ${cpu.avg.toFixed(0)}%`,
      evidence: `Last 30 s: average ${cpu.avg.toFixed(0)}%, lowest ${cpu.min.toFixed(0)}%`,
      rule: "Warn when CPU stays at or above 95% for 30 seconds",
    });
  } else if (s.cpu) {
    out.push({ id: "cpu-load", level: "unknown", title: "CPU load: collecting", evidence: "Needs 30 s of samples", rule: "Warn when CPU stays at or above 95% for 30 seconds" });
  }

  // CPU temperature (honest: usually not measurable)
  if (s.cpu) {
    out.push({
      id: "cpu-temp",
      level: "info",
      title: "CPU temperature not measured",
      evidence: s.cpu.packageTemp.note ?? "No safe user-mode source",
      rule: "Needs the optional sensor driver (Settings → Sensors)",
    });
  }

  // GPU temperature
  for (const g of s.gpu?.adapters ?? []) {
    if (g.temperature.value == null) continue;
    const key = `gpu.${g.luid}.temp`;
    const sus = sustained(getSeries(key), 30, nowSec);
    const t = g.temperature.value;
    const level: CheckLevel = sus && sus.min >= 92 ? "crit" : sus && sus.min >= 85 ? "warn" : "ok";
    out.push({
      id: `gpu-temp-${g.luid}`,
      level,
      title: `${g.name} at ${t.toFixed(0)} °C`,
      evidence: sus ? `Lowest in last 30 s: ${sus.min.toFixed(0)} °C` : "Current reading",
      rule: "Warn at 85 °C for 30 s, critical at 92 °C for 30 s",
    });
  }

  // Disk saturation
  const disk = sustained(getSeries("disk.active"), 30, nowSec);
  if (disk && disk.min >= 95) {
    out.push({ id: "disk-busy", level: "warn", title: "Disk busy above 95% for 30 s", evidence: `Average ${disk.avg.toFixed(0)}% active`, rule: "Warn when the busiest disk stays at or above 95% for 30 seconds" });
  }

  // Battery
  const p = s.power;
  if (p?.hasBattery) {
    const wear = p.wearPercent?.value;
    if (wear != null) {
      out.push({
        id: "battery-wear",
        level: wear >= 40 ? "warn" : "ok",
        title: `Battery wear ${wear.toFixed(0)}%`,
        evidence: `Full charge ${f.num((p.fullChargeCapacityMwh?.value ?? 0) / 1000, 1)} Wh of ${f.num((p.designCapacityMwh?.value ?? 0) / 1000, 1)} Wh design`,
        rule: "Warn when the battery holds less than 60% of its design capacity",
      });
    }
    const charge = p.percent?.value;
    if (charge != null && p.acOnline === false && charge <= 10) {
      out.push({ id: "battery-low", level: "warn", title: `Battery at ${charge.toFixed(0)}%`, evidence: "On battery power", rule: "Warn at 10% or less while unplugged" });
    }
  }

  // Network
  if (s.network && !s.network.connected) {
    out.push({ id: "network", level: "info", title: "No network connection", evidence: "No physical adapter reports a connected state", rule: "Shown for information" });
  }

  // Collector failures
  for (const [id, msg] of Object.entries(errors)) {
    out.push({ id: `err-${id}`, level: "warn", title: `The ${id} collector is failing`, evidence: msg, rule: "Any collector error is listed" });
  }

  const order: Record<CheckLevel, number> = { crit: 0, warn: 1, unknown: 2, info: 3, ok: 4 };
  return out.sort((a, b) => order[a.level] - order[b.level]);
}

export function headline(checks: HealthCheck[]): { level: CheckLevel; text: string } {
  const crit = checks.filter((c) => c.level === "crit").length;
  const warn = checks.filter((c) => c.level === "warn").length;
  if (crit) return { level: "crit", text: `${crit} critical ${crit === 1 ? "issue" : "issues"}${warn ? `, ${warn} ${warn === 1 ? "warning" : "warnings"}` : ""}` };
  if (warn) return { level: "warn", text: `${warn} ${warn === 1 ? "thing needs" : "things need"} attention` };
  if (checks.length === 0) return { level: "unknown", text: "Collecting data…" };
  return { level: "ok", text: "Everything checked looks healthy" };
}
