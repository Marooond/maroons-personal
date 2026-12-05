import { squarify } from "./treemap";

describe("squarify", () => {
  it("covers the whole area with areas proportional to values", () => {
    const items = [6, 6, 4, 3, 2, 2, 1].map((v, i) => ({ key: String(i), value: v }));
    const r = squarify(items, 0, 0, 600, 400);
    expect(r).toHaveLength(7);
    const total = r.reduce((a, b) => a + b.w * b.h, 0);
    expect(total).toBeCloseTo(240000, 3);
    for (const x of r) expect((x.w * x.h) / 240000).toBeCloseTo(Number(items[Number(x.key)]!.value) / 24, 5);
    for (const x of r) {
      expect(x.x).toBeGreaterThanOrEqual(-1e-6);
      expect(x.y).toBeGreaterThanOrEqual(-1e-6);
      expect(x.x + x.w).toBeLessThanOrEqual(600 + 1e-6);
      expect(x.y + x.h).toBeLessThanOrEqual(400 + 1e-6);
    }
  });
  it("ignores zero-size items and empty input", () => {
    expect(squarify([{ key: "a", value: 0 }], 0, 0, 10, 10)).toEqual([]);
    expect(squarify([], 0, 0, 10, 10)).toEqual([]);
  });
});
