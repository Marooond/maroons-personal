import { ACCENTS, PANELS, contrast, customAccent, ensureContrast, applyTheme } from "./theme";

describe("accent presets", () => {
  for (const [name, preset] of Object.entries(ACCENTS)) {
    for (const theme of ["dark", "light"] as const) {
      it(`${name} meets WCAG AA on ${theme} panels`, () => {
        const a = preset[theme];
        for (const panel of PANELS[theme]) expect(contrast(a.fg, panel)).toBeGreaterThanOrEqual(4.5);
        expect(contrast(a.fill, a.onFill)).toBeGreaterThanOrEqual(4.5);
      });
    }
  }

  it("keeps the signature maroon as the fill colour", () => {
    expect(ACCENTS.maroon.dark.fill).toBe("#B3263E");
    expect(ACCENTS.maroon.light.fg).toBe("#B3263E");
    // and documents why the dark text tint differs
    expect(contrast("#B3263E", "#0F1520")).toBeLessThan(4.5);
  });
});

describe("custom accent", () => {
  it("adjusts a low-contrast colour until it passes", () => {
    const c = customAccent("#202020", "dark");
    expect(c.adjusted).toBe(true);
    for (const p of PANELS.dark) expect(contrast(c.fg, p)).toBeGreaterThanOrEqual(4.5);
  });
  it("keeps a colour that already passes", () => {
    expect(ensureContrast("#22D3EE", "dark")).toBe("#22D3EE");
  });
});

describe("applyTheme", () => {
  it("sets data attributes and accent variables", () => {
    applyTheme({ theme: "light", accent: "maroon", customAccent: "#000000", density: "compact", fontScale: 1.1, reduceMotion: true });
    const root = document.documentElement;
    expect(root.dataset.theme).toBe("light");
    expect(root.dataset.density).toBe("compact");
    expect(root.dataset.reduceMotion).toBe("true");
    expect(root.style.getPropertyValue("--mp-accent")).toBe("#B3263E");
    applyTheme({ theme: "dark", accent: "cyan", customAccent: "#000000", density: "comfortable", fontScale: 1, reduceMotion: false });
    expect(root.dataset.theme).toBe("dark");
    expect(root.style.getPropertyValue("--mp-accent")).toBe("#22D3EE");
  });
});
