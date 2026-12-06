import { describe, expect, it } from "vitest";
import { browserMemory, hotspots, memoryParts, sortApps } from "./model";
import { safeCategories } from "./QuickActions";
import type { AppGroup } from "./types";

const GB = 1024 ** 3;

function g(id: string, name: string, p: Partial<AppGroup> = {}): AppGroup {
  return {
    id,
    name,
    exe: null,
    processCount: 1,
    cpu: 0,
    privateWs: 0,
    privateBytes: 0,
    ioReadBps: 0,
    ioWriteBps: 0,
    gpu: null,
    members: [],
    roots: [],
    isWindows: false,
    hasWindow: true,
    protectedReason: null,
    ...p,
  };
}

describe("hotspots", () => {
  it("picks the busiest app per resource and skips non-apps", () => {
    const apps = [
      g("win:memory compression", "Memory Compression", { privateWs: 9 * GB, isWindows: true }),
      g("c:\\chrome.exe", "Google Chrome", { cpu: 12, privateWs: 3 * GB, gpu: 4 }),
      g("c:\\game.exe", "Game", { cpu: 40, privateWs: 2 * GB, gpu: 85, ioReadBps: 5e6 }),
    ];
    const h = hotspots(apps);
    expect(h.cpu?.name).toBe("Game");
    expect(h.memory?.name).toBe("Google Chrome");
    expect(h.io?.name).toBe("Game");
    expect(h.gpu?.name).toBe("Game");
  });

  it("reports nothing rather than a zero-valued app", () => {
    const h = hotspots([g("a", "A", { cpu: 0, ioReadBps: null, ioWriteBps: null })]);
    expect(h.cpu).toBeNull();
    expect(h.io).toBeNull();
    expect(h.gpu).toBeNull();
  });
});

describe("sortApps", () => {
  it("sorts numerically with unknown CPU last, and by name", () => {
    const apps = [g("a", "b", { cpu: null }), g("b", "a", { cpu: 5 }), g("c", "c", { cpu: 50 })];
    expect(sortApps(apps, "cpu", true).map((x) => x.name)).toEqual(["c", "a", "b"]);
    expect(sortApps(apps, "name", false).map((x) => x.name)).toEqual(["a", "b", "c"]);
  });
});

describe("memoryParts", () => {
  it("adds up to the total and keeps compressed inside in-use", () => {
    const m = { total: 16 * GB, inUse: 6 * GB, compressed: 1 * GB, modified: 0.2 * GB, standby: 9 * GB, free: 0.8 * GB };
    const parts = memoryParts(m);
    expect(parts.reduce((s, p) => s + p.bytes, 0)).toBeCloseTo(16 * GB, -6);
    expect(parts.find((p) => p.key === "inUse")?.bytes).toBe(5 * GB);
    expect(parts.find((p) => p.key === "standby")?.explain).toMatch(/good/);
  });
});

describe("browserMemory", () => {
  it("sums browsers only", () => {
    const b = browserMemory([g("c:\\x\\chrome.exe", "Chrome", { privateWs: GB, processCount: 20 }), g("c:\\x\\msedge.exe", "Edge", { privateWs: GB / 2, processCount: 8 }), g("c:\\x\\code.exe", "Code", { privateWs: GB })]);
    expect(b.bytes).toBe(1.5 * GB);
    expect(b.processes).toBe(28);
  });
});

describe("safeCategories", () => {
  it("only offers available, non-empty safe-tier categories", () => {
    const ids = safeCategories({
      categories: [
        { category: { id: "user-temp", name: "Temp", tier: "safe" }, available: true, files: 10, bytes: 1 },
        { category: { id: "chrome-cache", name: "Chrome", tier: "safe" }, available: false, files: 50, bytes: 1 },
        { category: { id: "thumbnails", name: "Thumbs", tier: "safe" }, available: true, files: 0, bytes: 0 },
        { category: { id: "downloads", name: "Downloads", tier: "review" }, available: true, files: 5, bytes: 1 },
      ],
    });
    expect(ids).toEqual(["user-temp"]);
  });
});
