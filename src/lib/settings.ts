import { create } from "zustand";
import { errorMessage, inTauri, invoke } from "./ipc";
import { applyTheme, type AccentName, type ThemeMode } from "./theme";
import { toast } from "./toast";

export interface Settings {
  theme: ThemeMode;
  accent: AccentName;
  customAccent: string;
  density: "comfortable" | "compact";
  fontScale: number;
  reduceMotion: boolean;
  sidebarCollapsed: boolean;
  launchAtLogin: boolean;
  startMinimized: boolean;
  closeToTray: boolean;
  trayHintShown: boolean;
  restoreLastPage: boolean;
  lastPage: string;
  intervals: {
    fastMs: number;
    mediumMs: number;
    slowMs: number;
    backgroundFastMs: number;
    backgroundMediumMs: number;
    backgroundSlowMs: number;
  };
  batterySaver: boolean;
  notifications: {
    enabled: boolean;
    toasts: boolean;
    quietHours: boolean;
    quietStart: string;
    quietEnd: string;
    mutedKinds: string[];
  };
  sensors: { disabledCollectors: string[]; temperatureUnit: "c" | "f"; sensorDriverConsent: boolean };
  retention: { rawHours: number; minuteDays: number; hourDays: number; eventDays: number };
  ai: {
    enabled: boolean;
    provider: "ollama" | "anthropic" | "openai";
    model: string;
    baseUrl: string;
    rememberConsent: boolean;
    redactUsernames: boolean;
    redactPaths: boolean;
    redactHostnames: boolean;
    redactIps: boolean;
    redactMacs: boolean;
    redactSerials: boolean;
  };
  globalHotkey: string | null;
  overlay: { enabled: boolean; hotkey: string; metrics: string[] };
  automationsPaused: boolean;
  allowRunCommand: boolean;
  demoMode: boolean;
  overviewLayout: string;
}

export const DEFAULT_SETTINGS: Settings = {
  theme: "dark",
  accent: "cyan",
  customAccent: "#22D3EE",
  density: "comfortable",
  fontScale: 1,
  reduceMotion: false,
  sidebarCollapsed: false,
  launchAtLogin: false,
  startMinimized: false,
  closeToTray: true,
  trayHintShown: false,
  restoreLastPage: true,
  lastPage: "/",
  intervals: { fastMs: 1000, mediumMs: 2000, slowMs: 30000, backgroundFastMs: 5000, backgroundMediumMs: 10000, backgroundSlowMs: 120000 },
  batterySaver: false,
  notifications: { enabled: true, toasts: true, quietHours: false, quietStart: "22:00", quietEnd: "07:00", mutedKinds: [] },
  sensors: { disabledCollectors: [], temperatureUnit: "c", sensorDriverConsent: false },
  retention: { rawHours: 24, minuteDays: 30, hourDays: 365, eventDays: 365 },
  ai: {
    enabled: false,
    provider: "ollama",
    model: "",
    baseUrl: "http://127.0.0.1:11434",
    rememberConsent: false,
    redactUsernames: true,
    redactPaths: true,
    redactHostnames: true,
    redactIps: true,
    redactMacs: true,
    redactSerials: true,
  },
  globalHotkey: null,
  overlay: { enabled: false, hotkey: "Ctrl+Shift+O", metrics: ["cpu", "gpu", "gpuTemp", "ram"] },
  automationsPaused: false,
  allowRunCommand: false,
  demoMode: false,
  overviewLayout: "default",
};

interface SettingsState {
  settings: Settings;
  loaded: boolean;
  load: () => Promise<void>;
  update: (patch: Partial<Settings> | ((s: Settings) => Settings)) => Promise<boolean>;
}

function apply(s: Settings) {
  applyTheme({
    theme: s.theme,
    accent: s.accent,
    customAccent: s.customAccent,
    density: s.density,
    fontScale: s.fontScale,
    reduceMotion: s.reduceMotion,
  });
}

export const useSettings = create<SettingsState>((set, get) => ({
  settings: DEFAULT_SETTINGS,
  loaded: false,
  load: async () => {
    if (!inTauri) {
      apply(DEFAULT_SETTINGS);
      set({ loaded: true });
      return;
    }
    try {
      const s = await invoke<Settings>("get_settings");
      apply(s);
      set({ settings: s, loaded: true });
    } catch (e) {
      apply(DEFAULT_SETTINGS);
      set({ loaded: true });
      toast.error("Could not load settings", errorMessage(e));
    }
  },
  update: async (patch) => {
    const prev = get().settings;
    const next = typeof patch === "function" ? patch(prev) : { ...prev, ...patch };
    apply(next);
    set({ settings: next });
    if (!inTauri) return true;
    try {
      const saved = await invoke<Settings>("set_settings", { settings: next });
      set({ settings: saved });
      apply(saved);
      return true;
    } catch (e) {
      apply(prev);
      set({ settings: prev });
      toast.error("Setting not saved", errorMessage(e));
      return false;
    }
  },
}));

// The backend changes settings itself in a few places (e.g. applying a profile).
if (inTauri) {
  void import("@tauri-apps/api/event").then(({ listen }) => listen("settings-changed", () => void useSettings.getState().load()));
}

// Follow Windows light/dark changes when theme = system.
if (typeof window !== "undefined" && window.matchMedia) {
  window.matchMedia("(prefers-color-scheme: light)").addEventListener?.("change", () => {
    const s = useSettings.getState().settings;
    if (s.theme === "system") apply(s);
  });
}
