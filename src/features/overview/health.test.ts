import { healthChecks, headline, sustained } from "./health";
import type { Sections } from "@/lib/types";
import type { Series } from "@/lib/telemetry";
import type { Reading } from "@/lib/reading";

const live = <T,>(value: T): Reading<T> => ({ value, status: "live", source: "test", sampledAt: 0 });
const empty: Series = { t: [], v: [] };
const now = 10_000;
const flat = (v: number, secs = 40): Series => {
  const t: number[] = [];
  const vals: number[] = [];
  for (let i = secs; i >= 0; i--) {
    t.push(now - i);
    vals.push(v);
  }
  return { t, v: vals };
};

function disk(usedPercent: number) {
  return {
    disks: live([]),
    totalReadBps: live(0),
    totalWriteBps: live(0),
    maxActivePercent: live(0),
    volumes: live([{ root: "C:\\", label: "", fileSystem: "NTFS", driveType: "fixed" as const, total: 1000, free: 1000 - usedPercent * 10, usedPercent }]),
  };
}

describe("health checks", () => {
  it("flags a nearly full drive with the rule and evidence", () => {
    const c = healthChecks({ disk: disk(92) } as Partial<Sections>, {}, () => empty, now);
    const vol = c.find((x) => x.id === "vol-C:\\")!;
    expect(vol.level).toBe("warn");
    expect(vol.title).toBe("C: 92% full");
    expect(vol.rule).toMatch(/90%/);
    expect(headline(c).level).toBe("warn");
  });

  it("is critical at 95%", () => {
    const c = healthChecks({ disk: disk(96) } as Partial<Sections>, {}, () => empty, now);
    expect(c[0]!.level).toBe("crit");
  });

  it("requires CPU load to be sustained for 30 s", () => {
    const hot = healthChecks({}, {}, (k) => (k === "cpu.total" ? flat(99) : empty), now);
    expect(hot.find((x) => x.id === "cpu-load")?.level).toBe("warn");
    const spike = flat(20);
    spike.v[spike.v.length - 1] = 100;
    const ok = healthChecks({}, {}, (k) => (k === "cpu.total" ? spike : empty), now);
    expect(ok.find((x) => x.id === "cpu-load")?.level).toBe("ok");
  });

  it("does not call a short window sustained", () => {
    expect(sustained(flat(99, 10), 30, now)).toBeNull();
    expect(sustained(flat(99, 40), 30, now)?.min).toBe(99);
  });

  it("lists collector errors", () => {
    const c = healthChecks({}, { gpu: "PDH query failed" }, () => empty, now);
    expect(c.find((x) => x.id === "err-gpu")?.evidence).toBe("PDH query failed");
  });

  it("says healthy when every check passes", () => {
    const c = healthChecks({ disk: disk(40) } as Partial<Sections>, {}, () => empty, now);
    expect(headline(c)).toEqual({ level: "ok", text: "Everything checked looks healthy" });
  });

  it("uses the Memory page's pressure verdict for available RAM", () => {
    const GB = 1024 ** 3;
    const r = (value: number) => ({ value, status: "live", source: "test", note: null, sampledAt: now * 1000 });
    const memory = (level: "enough" | "tight" | "short") => ({
      total: r(16 * GB),
      available: r(1.7 * GB),
      commitPercent: { ...r(70), value: null },
      pressure: { level, headline: "", evidence: [], cacheCountedAsUsedPercent: 0 },
    });
    const tight = healthChecks({ memory: memory("tight") } as unknown as Partial<Sections>, {}, () => empty, now);
    expect(tight.find((x) => x.id === "available")?.level).toBe("warn");
    expect(tight.find((x) => x.id === "available")?.evidence).toMatch(/getting tight/);
    const short = healthChecks({ memory: memory("short") } as unknown as Partial<Sections>, {}, () => empty, now);
    expect(short.find((x) => x.id === "available")?.level).toBe("crit");
  });
});
