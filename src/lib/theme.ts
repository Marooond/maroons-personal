// Theme + accent application with WCAG AA contrast checking.

export type ThemeMode = "dark" | "light" | "system";
export type AccentName = "cyan" | "maroon" | "violet" | "emerald" | "custom";

interface AccentSet {
  fg: string; // text, lines, icons on panels
  fill: string; // button/selection backgrounds
  onFill: string; // text on the fill
}

/** Each preset is defined per theme so it passes AA on that theme's panels. */
export const ACCENTS: Record<Exclude<AccentName, "custom">, { label: string; dark: AccentSet; light: AccentSet }> = {
  cyan: {
    label: "Electric Cyan",
    dark: { fg: "#22D3EE", fill: "#22D3EE", onFill: "#04131A" },
    light: { fg: "#0E7490", fill: "#0E7490", onFill: "#FFFFFF" },
  },
  maroon: {
    label: "Maroon",
    // #B3263E is the signature colour; on dark panels text uses a lighter tint
    // (#B3263E alone is only 2.9:1 on #0F1520).
    dark: { fg: "#E25A72", fill: "#B3263E", onFill: "#FFFFFF" },
    light: { fg: "#B3263E", fill: "#B3263E", onFill: "#FFFFFF" },
  },
  violet: {
    label: "Violet",
    dark: { fg: "#A78BFA", fill: "#7C3AED", onFill: "#FFFFFF" },
    light: { fg: "#6D28D9", fill: "#6D28D9", onFill: "#FFFFFF" },
  },
  emerald: {
    label: "Emerald",
    dark: { fg: "#34D399", fill: "#34D399", onFill: "#052E1C" },
    light: { fg: "#047857", fill: "#047857", onFill: "#FFFFFF" },
  },
};

export const PANELS = {
  dark: ["#0F1520", "#131B28"],
  light: ["#FFFFFF", "#F7F9FC"],
} as const;

function hexToRgb(hex: string): [number, number, number] {
  const h = hex.replace("#", "");
  return [0, 2, 4].map((i) => parseInt(h.slice(i, i + 2), 16)) as [number, number, number];
}

function rgbToHex([r, g, b]: [number, number, number]): string {
  return "#" + [r, g, b].map((x) => Math.round(Math.max(0, Math.min(255, x))).toString(16).padStart(2, "0")).join("").toUpperCase();
}

export function luminance(hex: string): number {
  const [r, g, b] = hexToRgb(hex).map((c) => {
    const s = c / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  }) as [number, number, number];
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

export function contrast(a: string, b: string): number {
  const [l1, l2] = [luminance(a), luminance(b)].sort((x, y) => y - x) as [number, number];
  return (l1 + 0.05) / (l2 + 0.05);
}

/** Mixes toward white (dark theme) or black (light theme) until AA (4.5:1) holds on every panel. */
export function ensureContrast(hex: string, theme: "dark" | "light", min = 4.5): string {
  const target: [number, number, number] = theme === "dark" ? [255, 255, 255] : [0, 0, 0];
  const base = hexToRgb(hex);
  for (let t = 0; t <= 1.0001; t += 0.05) {
    const c = rgbToHex(base.map((v, i) => v + (target[i]! - v) * t) as [number, number, number]);
    if (PANELS[theme].every((p) => contrast(c, p) >= min)) return c;
  }
  return theme === "dark" ? "#FFFFFF" : "#000000";
}

export function customAccent(hex: string, theme: "dark" | "light"): AccentSet & { adjusted: boolean } {
  const fg = ensureContrast(hex, theme);
  const onFill = contrast(hex, "#FFFFFF") >= 4.5 ? "#FFFFFF" : contrast(hex, "#000000") >= 4.5 ? "#000000" : "#FFFFFF";
  const fill = contrast(hex, onFill) >= 4.5 ? hex : fg;
  return { fg, fill, onFill, adjusted: fg.toUpperCase() !== hex.toUpperCase() };
}

export function resolveTheme(mode: ThemeMode): "dark" | "light" {
  if (mode === "system") {
    return window.matchMedia?.("(prefers-color-scheme: light)").matches ? "light" : "dark";
  }
  return mode;
}

export function applyTheme(opts: {
  theme: ThemeMode;
  accent: AccentName;
  customAccent: string;
  density: string;
  fontScale: number;
  reduceMotion: boolean;
}) {
  const root = document.documentElement;
  const t = resolveTheme(opts.theme);
  root.dataset.theme = t;
  root.dataset.density = opts.density;
  root.dataset.reduceMotion = String(opts.reduceMotion);
  root.style.setProperty("--mp-font-scale", String(opts.fontScale));
  const set = opts.accent === "custom" ? customAccent(opts.customAccent, t) : ACCENTS[opts.accent][t];
  root.style.setProperty("--mp-accent", set.fg);
  root.style.setProperty("--mp-accent-fill", set.fill);
  root.style.setProperty("--mp-on-accent", set.onFill);
}
