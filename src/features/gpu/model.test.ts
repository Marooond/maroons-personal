import { describe, expect, it } from "vitest";
import { type DualGpu, type GpuApp, displayAdvice, suggestions } from "./model";

const RTX = "luid_0x0_0xB";
const IGPU = "luid_0x0_0xA";

function app(p: Partial<GpuApp>): GpuApp {
  return { luid: RTX, name: "x", exe: "C:\\x.exe", util: 5, pids: [1], background: null, isWindows: false, pref: null, ...p };
}

const base: DualGpu = {
  adapters: [
    { luid: IGPU, name: "Radeon 780M", vendor: "AMD", dedicatedTotal: 512e6, slot: "powerSaving" },
    { luid: RTX, name: "RTX 4060", vendor: "NVIDIA", dedicatedTotal: 8e9, slot: "highPerformance" },
  ],
  displays: { value: [
    { name: "Built-in display", connection: "Internal", width: 2560, height: 1600, refreshHz: 165, adapterLuid: IGPU },
    { name: "AOC 27G2", connection: "HDMI", width: 1920, height: 1080, refreshHz: 144, adapterLuid: RTX },
  ] },
  apps: [],
  prefs: [],
  sampledAt: 0,
};

describe("displayAdvice", () => {
  it("calls the screen wired to the dedicated GPU direct, and the other hybrid", () => {
    const a = displayAdvice(base);
    expect(a[0]!.direct).toBe(false);
    expect(a[0]!.text).toMatch(/copied through the Radeon 780M/);
    expect(a[1]!.direct).toBe(true);
    expect(a[1]!.text).toMatch(/fastest path/);
  });
});

describe("suggestions", () => {
  it("offers only everyday apps on the dedicated GPU that aren't already moved", () => {
    const d = {
      ...base,
      apps: [
        app({ name: "chrome.exe", exe: "C:\\c\\chrome.exe", background: "Google Chrome" }),
        app({ name: "chrome.exe", exe: "C:\\c\\chrome.exe", background: "Google Chrome", pids: [2] }),
        app({ name: "game.exe", exe: "C:\\g\\game.exe" }),
        app({ name: "discord.exe", exe: "C:\\d\\discord.exe", background: "Discord", pref: "powerSaving" }),
        app({ name: "spotify.exe", exe: "C:\\s\\spotify.exe", background: "Spotify", luid: IGPU }),
        app({ name: "dwm.exe", exe: "C:\\Windows\\System32\\dwm.exe", background: "x", isWindows: true }),
      ],
    };
    const s = suggestions(d)!;
    expect(s.offload.map((a) => a.exe)).toEqual(["C:\\c\\chrome.exe"]);
    expect(s.psName).toBe("Radeon 780M");
  });

  it("is null with one GPU", () => {
    expect(suggestions({ ...base, adapters: [base.adapters[0]!] })).toBeNull();
  });
});
