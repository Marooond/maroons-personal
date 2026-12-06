import {
  LayoutDashboard,
  Cpu,
  Gauge,
  ListTree,
  HardDrive,
  Network,
  AppWindow,
  Workflow,
  Gamepad2,
  Sparkles,
  FileBarChart,
  Settings,
  Activity,
  Eraser,
  MemoryStick,
  MonitorCog,
  Rocket,
  Wrench,
  HeartPulse,
  type LucideIcon,
} from "lucide-react";

export interface NavItem {
  path: string;
  label: string;
  icon: LucideIcon;
  /** Milestone that delivers the module; pages not yet built say so honestly. */
  milestone: string;
  /** Shown in the sidebar. Toolbox items stay hidden until they exist. */
  visible: boolean;
  group: "main" | "toolbox";
  keywords?: string;
}

export const NAV: NavItem[] = [
  { path: "/overview", label: "Overview", icon: LayoutDashboard, milestone: "M2", visible: true, group: "main", keywords: "dashboard health home" },
  { path: "/hardware", label: "Hardware", icon: Cpu, milestone: "M2", visible: true, group: "main", keywords: "sensors temperature inventory gpu cpu ram" },
  { path: "/performance", label: "Performance", icon: Gauge, milestone: "M3", visible: true, group: "main", keywords: "startup profiles power plan" },
  { path: "/processes", label: "Processes", icon: ListTree, milestone: "M3", visible: true, group: "main", keywords: "task manager end task kill" },
  { path: "/storage", label: "Storage", icon: HardDrive, milestone: "M4", visible: true, group: "main", keywords: "disk space duplicates cleanup drives" },
  { path: "/network", label: "Network", icon: Network, milestone: "M4", visible: true, group: "main", keywords: "wifi ping diagnostics bandwidth adapters" },
  { path: "/apps", label: "Applications", icon: AppWindow, milestone: "M5", visible: true, group: "main", keywords: "installed programs uninstall" },
  { path: "/automation", label: "Automation", icon: Workflow, milestone: "M6", visible: true, group: "main", keywords: "rules triggers alerts schedule" },
  { path: "/games", label: "Game Centre", icon: Gamepad2, milestone: "M5", visible: true, group: "main", keywords: "steam epic overlay fps sessions" },
  { path: "/ai", label: "AI Assistant", icon: Sparkles, milestone: "M8", visible: true, group: "main", keywords: "ollama claude explain" },
  { path: "/reports", label: "Reports", icon: FileBarChart, milestone: "M7", visible: true, group: "main", keywords: "export csv pdf" },
  { path: "/settings", label: "Settings", icon: Settings, milestone: "M1", visible: true, group: "main", keywords: "theme accent preferences" },
  { path: "/modes", label: "Performance modes", icon: Rocket, milestone: "M10", visible: true, group: "toolbox", keywords: "fan fans thermal quiet balanced performance turbo gaming mode legion power mode temperature" },
  { path: "/right-now", label: "Right Now", icon: Activity, milestone: "M10", visible: true, group: "toolbox", keywords: "busy slow what is using" },
  { path: "/cleanup", label: "Clean Up", icon: Eraser, milestone: "M11", visible: false, group: "toolbox", keywords: "junk space recover" },
  { path: "/gpus", label: "Dual GPU", icon: MonitorCog, milestone: "M10", visible: true, group: "toolbox", keywords: "graphics nvidia amd radeon rtx integrated dedicated gpu preference hybrid optimus" },
  { path: "/memory", label: "Memory", icon: MemoryStick, milestone: "M10", visible: true, group: "toolbox", keywords: "ram standby pressure leak" },
  { path: "/repair", label: "Repair & Updates", icon: Wrench, milestone: "M12", visible: false, group: "toolbox", keywords: "sfc dism chkdsk winget drivers" },
  { path: "/health", label: "Health Check", icon: HeartPulse, milestone: "M12", visible: false, group: "toolbox", keywords: "scan findings" },
];

export const MAIN_NAV = NAV.filter((n) => n.group === "main");
