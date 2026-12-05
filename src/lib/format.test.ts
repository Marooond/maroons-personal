import * as f from "./format";
import { score } from "./palette";
import { withAge, hasValue } from "./reading";

describe("format", () => {
  it("bytes", () => {
    expect(f.bytes(0)).toBe("0 B");
    expect(f.bytes(1536)).toBe("1.5 KB");
    expect(f.bytes(16 * 1024 ** 3)).toBe("16.0 GB");
    expect(f.bytes(null)).toBe("—");
  });
  it("rates, bits, temps, durations", () => {
    expect(f.rate(2048)).toBe("2.0 KB/s");
    expect(f.bits(1_000_000_000)).toBe("1.0 Gbps");
    expect(f.temp(50, "f")).toBe("122 °F");
    expect(f.duration(3 * 86400 + 3600 * 2 + 60 * 5)).toBe("3d 2h 5m");
    expect(f.mhz(3801)).toBe("3.80 GHz");
  });
});

describe("reading helpers", () => {
  it("ages live readings into cached after 2× the interval", () => {
    const r = { value: 1, status: "live" as const, source: "x", sampledAt: 0 };
    expect(withAge(r, 1900, 1000).status).toBe("live");
    expect(withAge(r, 2100, 1000).status).toBe("cached");
  });
  it("hasValue ignores N/A readings", () => {
    expect(hasValue({ value: null, status: "unsupported", source: "x", sampledAt: 0 })).toBe(false);
    expect(hasValue({ value: 0, status: "live", source: "x", sampledAt: 0 })).toBe(true);
  });
});

describe("palette scoring", () => {
  const item = { id: "1", title: "Processes", group: "Page", keywords: "task manager kill", run: () => {} };
  it("matches titles and keywords, requires every word", () => {
    expect(score(item, "proc")).toBeGreaterThan(0);
    expect(score(item, "task kill")).toBeGreaterThan(0);
    expect(score(item, "task banana")).toBe(0);
    expect(score(item, "proc")).toBeGreaterThan(score(item, "kill"));
  });
});
