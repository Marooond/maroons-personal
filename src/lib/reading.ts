// The data truth model. Mirrors `Reading<T>` in src-tauri/crates/core.

export type DataStatus =
  | "live" // sampled this cycle
  | "cached" // last good value, older than 2× refresh interval
  | "unavailable" // hardware/sensor not present
  | "unsupported" // OS/driver doesn't expose it
  | "permission_required" // needs admin or group membership
  | "error" // collector failed; see note
  | "simulated"; // ONLY in Demo Mode (off by default, watermarked)

export interface Reading<T> {
  value: T | null;
  unit?: string;
  status: DataStatus;
  source: string;
  sampledAt: number;
  note?: string;
}

export const STATUS_LABEL: Record<DataStatus, string> = {
  live: "LIVE",
  cached: "CACHED",
  unavailable: "N/A",
  unsupported: "N/A",
  permission_required: "ADMIN",
  error: "ERROR",
  simulated: "DEMO",
};

export const STATUS_DESCRIPTION: Record<DataStatus, string> = {
  live: "Sampled in the latest refresh cycle.",
  cached: "Last good value; the source has not reported recently.",
  unavailable: "This hardware or sensor is not present or not active.",
  unsupported: "Windows or the driver does not expose this value.",
  permission_required: "Reading this needs administrator rights.",
  error: "The collector failed to read this value.",
  simulated: "Simulated value (Demo Mode). Not real data.",
};

/** Has a usable value. */
export function hasValue<T>(r: Reading<T> | undefined | null): r is Reading<T> & { value: T } {
  return !!r && r.value !== null && r.value !== undefined && (r.status === "live" || r.status === "cached" || r.status === "simulated");
}

/** Re-labels a live reading as cached when it is older than 2× the refresh interval. */
export function withAge<T>(r: Reading<T>, now: number, refreshMs: number): Reading<T> {
  if (r.status === "live" && now - r.sampledAt > refreshMs * 2) return { ...r, status: "cached" };
  return r;
}

export function missing<T>(source: string, note: string, status: DataStatus = "unavailable"): Reading<T> {
  return { value: null, status, source, sampledAt: Date.now(), note };
}
