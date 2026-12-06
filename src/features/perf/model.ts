// Types and pure helpers for the Performance modes page (unit-tested).

export type Mode = "quiet" | "balanced" | "performance";
export type PowerMode = "bestEfficiency" | "balanced" | "bestPerformance";

export interface PerfInfo {
  powerMode: PowerMode | null;
  powerModeGuid: string | null;
  powerPlan: string | null;
  helper: { installed: boolean; outdated: boolean; supported: boolean };
  mode: Mode | null;
  restorePending: boolean;
}

/** One reading from the Legion helper; null fields were not reported. */
export interface PerfLive {
  mode: number | null;
  fanCount: number | null;
  fan1: number | null;
  fan2: number | null;
  /** Where the fan speeds came from ("feature" on newer Legions); null when not reported. */
  fanSource: "feature" | "gamezone" | null;
  cpuTemp: number | null;
  gpuTemp: number | null;
  at: number;
}

export const MODES: { id: Mode; label: string; power: PowerMode; powerLabel: string; thermalLabel: string; blurb: string }[] = [
  {
    id: "quiet",
    label: "Quiet",
    power: "bestEfficiency",
    powerLabel: "Best power efficiency",
    thermalLabel: "Quiet",
    blurb: "Low fan noise and longer battery. For browsing, work and video; games run slower.",
  },
  {
    id: "balanced",
    label: "Balanced",
    power: "balanced",
    powerLabel: "Balanced",
    thermalLabel: "Balanced",
    blurb: "The everyday default: good performance with moderate fans.",
  },
  {
    id: "performance",
    label: "Performance",
    power: "bestPerformance",
    powerLabel: "Best performance",
    thermalLabel: "Performance",
    blurb: "Highest CPU and GPU power limits and faster fans, for the most FPS. Louder and warmer; best on the charger.",
  },
];

export function thermalLabel(code: number | null | undefined): string {
  return code === 1 ? "Quiet" : code === 2 ? "Balanced" : code === 3 ? "Performance" : code == null ? "—" : `Custom (${code})`;
}

/** Fan speed in RPM; 0 means the fan is stopped (normal when cool). */
export function fanText(rpm: number | null | undefined): string {
  if (rpm == null) return "—";
  return rpm === 0 ? "Stopped" : `${rpm.toLocaleString()} RPM`;
}
