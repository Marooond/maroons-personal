import { describe, expect, it } from "vitest";
import { MODES, fanText, thermalLabel } from "./model";

describe("performance modes", () => {
  it("map each mode to the matching Windows power mode and Legion mode", () => {
    expect(MODES.map((m) => [m.id, m.power, m.thermalLabel])).toEqual([
      ["quiet", "bestEfficiency", "Quiet"],
      ["balanced", "balanced", "Balanced"],
      ["performance", "bestPerformance", "Performance"],
    ]);
  });

  it("labels Legion thermal codes and unknown ones honestly", () => {
    expect(thermalLabel(1)).toBe("Quiet");
    expect(thermalLabel(3)).toBe("Performance");
    expect(thermalLabel(255)).toBe("Custom (255)");
    expect(thermalLabel(null)).toBe("—");
  });

  it("shows stopped fans as stopped, not as a missing value", () => {
    expect(fanText(0)).toBe("Stopped");
    expect(fanText(null)).toBe("—");
    expect(fanText(4200)).toMatch(/4.?200 RPM/);
  });
});
