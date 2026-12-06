import { runQuick, useTrayQuick } from "@/features/toolkit/QuickActions";
import { useEffect, type ReactNode } from "react";
import { NavLink, useLocation, useNavigate } from "react-router-dom";
import { ArrowDown, ArrowUp, Bell, ChevronsLeft, ChevronsRight, FileText, FolderOpen, Moon, Search, Shield, ShieldCheck, Sun, Thermometer } from "lucide-react";
import { NAV } from "@/nav";
import { useSettings } from "@/lib/settings";
import { useTelemetry } from "@/lib/telemetry";
import { usePalette } from "@/lib/palette";
import { invoke, inTauri } from "@/lib/ipc";
import { listen } from "@tauri-apps/api/event";
import { hasValue } from "@/lib/reading";
import * as f from "@/lib/format";
import { cx, Kbd, Tip } from "./ui";
import { useAlertsSummary } from "@/lib/alertsSummary";
import { runAction, type Issued } from "@/lib/actions";
import { Gauge, Zap } from "lucide-react";

function Sidebar() {
  const collapsed = useSettings((s) => s.settings.sidebarCollapsed);
  const update = useSettings((s) => s.update);
  const items = NAV.filter((n) => n.visible);
  const main = items.filter((n) => n.group === "main");
  const toolbox = items.filter((n) => n.group === "toolbox");
  const link = (n: (typeof NAV)[number], i: number) => {
    const Icon = n.icon;
    const shortcut = n.group === "main" && i < 9 ? `Ctrl+${i + 1}` : n.path === "/settings" ? "Ctrl+," : undefined;
    const el = (
      <NavLink
        key={n.path}
        to={n.path}
        aria-label={collapsed ? n.label : undefined}
        className={({ isActive }) =>
          cx(
            "group relative flex h-9 items-center gap-3 rounded-[10px] px-3 text-sm mp-transition",
            isActive ? "bg-hover text-text" : "text-muted hover:bg-hover hover:text-text",
          )
        }
      >
        {({ isActive }) => (
          <>
            {isActive && <span className="absolute left-0 top-2 h-5 w-[3px] rounded-full bg-accent" style={{ boxShadow: "var(--mp-glow)" }} aria-hidden />}
            <Icon className={cx("size-[18px] shrink-0", isActive && "text-accent")} aria-hidden />
            {!collapsed && <span className="flex-1 truncate">{n.label}</span>}
            {!collapsed && shortcut && <span className="text-[10px] text-muted opacity-0 group-hover:opacity-100">{shortcut}</span>}
          </>
        )}
      </NavLink>
    );
    return collapsed ? (
      <Tip key={n.path} label={`${n.label}${shortcut ? ` (${shortcut})` : ""}`} side="right">
        {el}
      </Tip>
    ) : (
      el
    );
  };
  return (
    <nav aria-label="Main" className={cx("flex shrink-0 flex-col border-r border-border bg-panel py-3 mp-transition", collapsed ? "w-[60px] px-2" : "w-[224px] px-3")}>
      <div className={cx("mb-4 flex items-center gap-2 px-1", collapsed && "justify-center")}>
        <div className="grid size-8 place-items-center rounded-[10px] border border-border bg-bg text-accent" aria-hidden>
          <svg viewBox="0 0 512 512" className="size-5">
            <path d="M120 360 V160 L256 290 L392 160 V360" fill="none" stroke="currentColor" strokeWidth="48" strokeLinecap="round" strokeLinejoin="round" />
          </svg>
        </div>
        {!collapsed && (
          <div className="leading-tight">
            <div className="text-sm font-semibold">Maroon's Personal</div>
            <div className="text-[11px] text-muted">PC Control Centre</div>
          </div>
        )}
      </div>
      <div className="flex flex-1 flex-col gap-0.5 overflow-y-auto">
        {main.map(link)}
        {toolbox.length > 0 && (
          <>
            <div className={cx("mb-1 mt-4 px-3 text-[10px] font-semibold uppercase tracking-wider text-muted", collapsed && "sr-only")}>Toolbox</div>
            {toolbox.map(link)}
          </>
        )}
      </div>
      <button
        onClick={() => update({ sidebarCollapsed: !collapsed })}
        aria-label={collapsed ? "Expand sidebar" : "Collapse sidebar"}
        className="mt-2 flex h-9 items-center justify-center gap-2 rounded-[10px] text-muted hover:bg-hover hover:text-text"
      >
        {collapsed ? <ChevronsRight className="size-4" /> : <ChevronsLeft className="size-4" />}
        {!collapsed && <span className="text-xs">Collapse</span>}
      </button>
    </nav>
  );
}

function StatusItem({ label, value, title, tone }: { label: string; value: ReactNode; title: string; tone?: "warn" | "crit" }) {
  return (
    <div className="flex items-baseline gap-1.5" title={title}>
      <span className="text-[11px] uppercase tracking-wide text-muted">{label}</span>
      <span className={cx("num text-[13px]", tone === "crit" ? "text-crit" : tone === "warn" ? "text-warn" : "text-text")}>{value}</span>
    </div>
  );
}

function StatusBar() {
  const s = useTelemetry((x) => x.sections);
  const unit = useSettings((x) => x.settings.sensors.temperatureUnit);
  const theme = useSettings((x) => x.settings.theme);
  const update = useSettings((x) => x.update);
  const setPalette = usePalette((x) => x.setOpen);
  const alerts = useAlertsSummary();
  const cpu = s.cpu?.total;
  const ram = s.memory?.usedPercent;
  const gpu = s.gpu?.maxUtilization;
  const gpuT = s.gpu?.maxTemperature;
  const elevated = s.system?.elevated ?? false;
  const tone = (v: number | null | undefined, w: number, c: number) => (v == null ? undefined : v >= c ? "crit" : v >= w ? "warn" : undefined);
  return (
    <header className="flex h-11 shrink-0 items-center gap-5 border-b border-border bg-panel px-4" aria-label="Live status">
      <StatusItem label="CPU" value={hasValue(cpu) ? f.pct(cpu.value) : "N/A"} title={cpu?.source ?? ""} tone={tone(cpu?.value, 80, 95)} />
      <StatusItem label="GPU" value={hasValue(gpu) ? f.pct(gpu.value) : "N/A"} title={gpu?.note ?? gpu?.source ?? ""} />
      <StatusItem label="RAM" value={hasValue(ram) ? f.pct(ram.value) : "N/A"} title={ram?.source ?? ""} tone={tone(ram?.value, 85, 95)} />
      <div className="flex items-center gap-1.5" title={`CPU: ${s.cpu?.packageTemp.note ?? ""}\nGPU: ${gpuT?.note ?? gpuT?.source ?? ""}`}>
        <Thermometer className="size-3.5 text-muted" aria-hidden />
        <span className="sr-only">Temperatures:</span>
        <span className="num text-[13px] text-muted">CPU N/A</span>
        <span className={cx("num text-[13px]", hasValue(gpuT) ? "text-text" : "text-muted")}>GPU {hasValue(gpuT) ? f.temp(gpuT.value, unit) : "N/A"}</span>
      </div>
      <div className="flex items-center gap-2" title={s.network?.rxBps.source}>
        <ArrowDown className="size-3.5 text-ok" aria-label="Download" />
        <span className="num w-20 text-[13px]">{s.network ? (s.network.connected ? f.rate(s.network.rxBps.value) : "Offline") : "…"}</span>
        <ArrowUp className="size-3.5 text-blue" aria-label="Upload" />
        <span className="num w-20 text-[13px]">{s.network?.connected ? f.rate(s.network.txBps.value) : ""}</span>
      </div>
      <div className="flex-1" />
      <button onClick={() => setPalette(true)} className="flex h-8 items-center gap-2 rounded-[10px] border border-border bg-panel-2 px-3 text-xs text-muted hover:text-text" aria-label="Open command palette (Ctrl+K)">
        <Search className="size-3.5" aria-hidden />
        Search
        <Kbd>Ctrl K</Kbd>
      </button>
      <Tip label={theme === "light" ? "Switch to dark theme" : "Switch to light theme"}>
        <button aria-label="Toggle theme" className="rounded-lg p-1.5 text-muted hover:bg-hover hover:text-text" onClick={() => update({ theme: theme === "light" ? "dark" : "light" })}>
          {theme === "light" ? <Moon className="size-4" /> : <Sun className="size-4" />}
        </button>
      </Tip>
      {alerts}
      <Tip label={elevated ? "Running as administrator" : "Running as a standard user (least privilege). Admin-only features show a shield."}>
        <span tabIndex={0} className={cx("flex items-center gap-1 text-xs", elevated ? "text-warn" : "text-muted")} aria-label={elevated ? "Elevated: administrator" : "Not elevated: standard user"}>
          {elevated ? <ShieldCheck className="size-4" /> : <Shield className="size-4" />}
          {elevated ? "Admin" : "User"}
        </span>
      </Tip>
    </header>
  );
}

/** Ctrl+1…9, Ctrl+, Ctrl+K, Ctrl+F, Ctrl+Shift+R. */
function useShortcuts() {
  const navigate = useNavigate();
  const setPalette = usePalette((s) => s.setOpen);
  useEffect(() => {
    const main = NAV.filter((n) => n.group === "main");
    const h = (e: KeyboardEvent) => {
      if (!e.ctrlKey || e.altKey) return;
      if (e.key === "k" || e.key === "K") {
        e.preventDefault();
        setPalette(true);
      } else if (e.key === ",") {
        e.preventDefault();
        navigate("/settings");
      } else if (!e.shiftKey && /^[1-9]$/.test(e.key)) {
        const n = main[Number(e.key) - 1];
        if (n) {
          e.preventDefault();
          navigate(n.path);
        }
      } else if (e.key === "f" || e.key === "F") {
        const el = document.querySelector<HTMLInputElement>("[data-page-search]");
        if (el) {
          e.preventDefault();
          el.focus();
          el.select();
        }
      } else if (e.shiftKey && (e.key === "R" || e.key === "r")) {
        e.preventDefault();
        navigate("/reports?new=1");
      }
    };
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
  }, [navigate, setPalette]);
}

function useGlobalPaletteItems() {
  const navigate = useNavigate();
  const register = usePalette((s) => s.register);
  const update = useSettings((s) => s.update);
  useEffect(() => {
    register("nav", [
      ...NAV.filter((n) => n.visible).map((n) => ({ id: `nav:${n.path}`, title: n.label, group: "Page", icon: n.icon, keywords: n.keywords, run: () => navigate(n.path) })),
      { id: "act:theme-dark", title: "Use dark theme", group: "Action", icon: Moon, run: () => update({ theme: "dark" }) },
      { id: "act:theme-light", title: "Use light theme", group: "Action", icon: Sun, run: () => update({ theme: "light" }) },
      { id: "act:theme-system", title: "Follow Windows theme", group: "Action", icon: Sun, run: () => update({ theme: "system" }) },
      { id: "act:logs", title: "Open log folder", group: "Action", icon: FileText, run: () => invoke("open_log_folder").catch(() => {}) },
      { id: "act:data", title: "Open data folder", group: "Action", icon: FolderOpen, run: () => invoke("open_data_folder").catch(() => {}) },
      { id: "set:sensor-availability", title: "Sensor availability", group: "Setting", icon: Thermometer, keywords: "sensors capabilities", run: () => navigate("/hardware?tab=availability") },
      ...(
        [
          ["appearance", "Appearance: theme, accent, density, text size"],
          ["startup", "Startup: launch at login, start minimised, tray"],
          ["refresh", "Refresh intervals and battery saver"],
          ["notifications", "Notification settings"],
          ["privacy", "Privacy and data sharing"],
          ["sensors", "Sensors, collectors and temperature unit"],
          ["data", "Data: retention, database, backup"],
          ["shortcuts", "Keyboard shortcuts"],
          ["about", "About Maroon's Personal"],
        ] as const
      ).map(([sec, title]) => ({ id: `set:${sec}`, title, group: "Setting", icon: sec === "notifications" ? Bell : Sun, run: () => navigate(`/settings?section=${sec}`) })),
      ...(["balanced", "performance", "quiet"] as const).map((id) => ({
        id: `act:profile-${id}`,
        title: `Apply profile: ${id[0]!.toUpperCase()}${id.slice(1)}`,
        group: "Action",
        icon: Gauge,
        keywords: "power plan performance profile switch",
        run: () => void runAction(() => invoke<Issued>("prepare_apply_profile", { id }), { confirmLabel: "Apply" }),
      })),
      { id: "tool:cleanup", title: "Clean up temporary files", group: "Action", icon: FolderOpen, keywords: "junk temp cache recycle bin space", run: () => navigate("/storage?tab=cleanup") },
      { id: "tool:dupes", title: "Find duplicate files", group: "Action", icon: FolderOpen, keywords: "duplicates copies", run: () => navigate("/storage?tab=duplicates") },
      { id: "tool:analyser", title: "Space analyser: what is taking space", group: "Action", icon: FolderOpen, keywords: "disk full treemap largest", run: () => navigate("/storage?tab=analyser") },
      { id: "tool:netdiag", title: "Network diagnostics", group: "Action", icon: FolderOpen, keywords: "internet not working ping dns traceroute", run: () => navigate("/network?tab=diagnostics") },
      { id: "tool:connections", title: "Network connections", group: "Action", icon: FolderOpen, keywords: "ports tcp udp", run: () => navigate("/network?tab=connections") },
      { id: "quick:clean", title: "Quick action: clean temporary files", group: "Action", icon: Zap, keywords: "junk temp cache quick", run: () => void runQuick("clean") },
      { id: "quick:bin", title: "Quick action: empty the Recycle Bin", group: "Action", icon: Zap, keywords: "trash recycle quick", run: () => void runQuick("bin") },
      { id: "quick:heaviest", title: "Quick action: close the heaviest app", group: "Action", icon: Zap, keywords: "memory ram slow quick", run: () => void runQuick("heaviest") },
      { id: "quick:explorer", title: "Quick action: restart Windows Explorer", group: "Action", icon: Zap, keywords: "taskbar start menu frozen quick", run: () => void runQuick("explorer") },
      { id: "quick:dns", title: "Quick action: flush DNS cache", group: "Action", icon: Zap, keywords: "internet websites dns quick", run: () => void runQuick("dns") },
      { id: "act:profile-revert", title: "Revert last profile", group: "Action", icon: Gauge, keywords: "undo profile", run: () => void runAction(() => invoke<Issued>("prepare_revert_profile"), { confirmLabel: "Revert" }) },
    ]);
  }, [navigate, register, update]);
}

/** Tray → Switch profile: profiles always show their diff, so the dialog opens here. */
function useTrayProfile() {
  useEffect(() => {
    if (!inTauri) return;
    const un = listen<string>("tray-profile", (e) => void runAction(() => invoke<Issued>("prepare_apply_profile", { id: e.payload }), { confirmLabel: "Apply" }));
    return () => void un.then((u) => u());
  }, []);
}

export function Shell({ children }: { children: ReactNode }) {
  useShortcuts();
  useTrayProfile();
  useTrayQuick();
  useGlobalPaletteItems();
  const loc = useLocation();
  const update = useSettings((s) => s.update);
  const restore = useSettings((s) => s.settings.restoreLastPage);
  const demo = useSettings((s) => s.settings.demoMode);
  useEffect(() => {
    if (!restore) return;
    const t = setTimeout(() => update((s) => (s.lastPage === loc.pathname ? s : { ...s, lastPage: loc.pathname })), 800);
    return () => clearTimeout(t);
  }, [loc.pathname, restore, update]);
  return (
    <div className="flex h-full">
      <a href="#main" className="sr-only focus:not-sr-only focus:fixed focus:left-2 focus:top-2 focus:z-50 focus:rounded-lg focus:bg-panel focus:p-2">
        Skip to content
      </a>
      <Sidebar />
      <div className="flex min-w-0 flex-1 flex-col">
        <StatusBar />
        <main id="main" tabIndex={-1} className="min-h-0 flex-1 overflow-y-auto">
          {children}
        </main>
      </div>
      {demo && <div className="demo-watermark">DEMO MODE: SIMULATED DATA</div>}
    </div>
  );
}
