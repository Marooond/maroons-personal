// Pure logic for the Dual GPU page (unit-tested).

export type Pref = "auto" | "powerSaving" | "highPerformance";

export interface GpuAdapter {
  luid: string;
  name: string;
  vendor: string;
  dedicatedTotal: number;
  slot: "highPerformance" | "powerSaving" | "other";
}

export interface GpuDisplay {
  name: string;
  connection: string;
  width: number | null;
  height: number | null;
  refreshHz: number | null;
  adapterLuid: string;
}

export interface GpuApp {
  luid: string;
  name: string;
  exe: string | null;
  util: number;
  pids: number[];
  background: string | null;
  isWindows: boolean;
  pref: Pref | null;
}

export interface DualGpu {
  adapters: GpuAdapter[];
  displays: { value: GpuDisplay[] | null } | GpuDisplay[];
  apps: GpuApp[];
  prefs: { app: string; pref: Pref; raw: string }[];
  sampledAt: number;
}

export const fileName = (p: string) => p.split(/[\\/]/).pop() ?? p;

/** The backend returns displays as a Reading; accept a plain list too. */
export function displaysOf(d: DualGpu): GpuDisplay[] {
  return Array.isArray(d.displays) ? d.displays : (d.displays.value ?? []);
}

/** One plain-language line per screen about how game frames reach it. */
export function displayAdvice(d: DualGpu): { display: string; direct: boolean; text: string }[] {
  const hp = d.adapters.find((a) => a.slot === "highPerformance");
  const ps = d.adapters.find((a) => a.slot === "powerSaving");
  return displaysOf(d).map((s) => {
    const on = d.adapters.find((a) => a.luid === s.adapterLuid);
    if (!hp || !on) return { display: s.name, direct: true, text: `Wired to ${on?.name ?? "an unknown GPU"}.` };
    if (on.luid === hp.luid) {
      return { display: s.name, direct: true, text: `Wired to the ${hp.name}: games shown here go straight to the screen. This is the fastest path.` };
    }
    return {
      display: s.name,
      direct: false,
      text:
        `Wired to the ${on.name}. Games rendered on the ${hp.name} are copied through the ${ps?.name ?? on.name} to reach this screen (hybrid mode), ` +
        `which usually costs some FPS and adds a little latency. For the most FPS here, switch the laptop's GPU mode to dedicated/discrete in the maker's app ` +
        `(needs a restart, uses more battery), or play on a screen wired to the ${hp.name}.`,
    };
  });
}

/** Everyday apps sitting on the high-performance GPU that can move to the power-saving one. */
export function suggestions(d: DualGpu): { offload: GpuApp[]; hpName: string; psName: string } | null {
  const hp = d.adapters.find((a) => a.slot === "highPerformance");
  const ps = d.adapters.find((a) => a.slot === "powerSaving");
  if (!hp || !ps || hp.luid === ps.luid) return null;
  const seen = new Set<string>();
  const offload = d.apps.filter((a) => {
    if (a.luid !== hp.luid || !a.background || !a.exe || a.isWindows || a.pref === "powerSaving") return false;
    const k = a.exe.toLowerCase();
    if (seen.has(k)) return false;
    seen.add(k);
    return true;
  });
  return { offload, hpName: hp.name, psName: ps.name };
}
