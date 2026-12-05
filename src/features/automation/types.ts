// Mirrors mp-automation / mp-alerts (serde tagged enums).

export type Cmp = "above" | "below";

export type Trigger =
  | { type: "schedule"; cron: string }
  | { type: "interval"; minutes: number }
  | { type: "app_start" }
  | { type: "process_started"; name: string }
  | { type: "process_stopped"; name: string }
  | { type: "folder_changed"; path: string }
  | { type: "metric"; key: string; op: Cmp; value: number; for_secs: number }
  | { type: "battery_below"; percent: number }
  | { type: "network_connected" }
  | { type: "network_disconnected" }
  | { type: "alert_fired"; alert_id: string | null }
  | { type: "manual" };

export type Condition =
  | { type: "time_window"; start: string; end: string }
  | { type: "on_ac" }
  | { type: "on_battery" }
  | { type: "process_running"; name: string }
  | { type: "metric"; key: string; op: Cmp; value: number }
  | { type: "days_of_week"; days: number[] };

export interface OrganizeSpec {
  folder: string;
  by: "type" | "month" | "pattern";
  mode: "move" | "copy";
  pattern: string;
  target: string;
  minAgeHours: number;
}

export type ActionSpec =
  | { type: "notify"; title: string; body: string }
  | { type: "launch_url"; url: string }
  | { type: "launch_app"; path: string; args: string }
  | { type: "switch_profile"; profile_id: string }
  | ({ type: "organize_files" } & OrganizeSpec)
  | { type: "end_process"; name: string }
  | { type: "log"; message: string }
  | { type: "generate_report"; kind: string };

export interface Rule {
  id: string;
  name: string;
  enabled: boolean;
  trigger: Trigger;
  conditions: Condition[];
  actions: ActionSpec[];
  maxRunsPerHour: number;
  approvedHash?: string | null;
  pausedReason?: string | null;
}

export interface RuleRow extends Rule {
  needsApproval: boolean;
  lastRun: Run | null;
}

export interface Run {
  id: number;
  ruleId: string;
  startedAt: number;
  durationMs: number;
  trigger: string;
  dryRun: boolean;
  ok: boolean;
  result: string;
  files: { folder: string; mode: string; done: { from: string; to: string; ok: boolean; error: string | null }[]; undone?: boolean }[];
  error: string | null;
}

export interface Pending {
  id: string;
  ruleId: string;
  ruleName: string;
  kind: "approve_files" | "end_process";
  message: string;
  data: { plan?: { from: string; to: string; size: number }[]; name?: string };
  at: number;
}

export interface AlertRule {
  id: string;
  name: string;
  metric: string;
  op: Cmp;
  threshold: number;
  clearAt: number;
  forSecs: number;
  severity: "warning" | "critical";
  enabled: boolean;
  snoozedUntil: number | null;
  unit: string;
}

export const METRICS: { key: string; label: string; unit: string }[] = [
  { key: "cpu.total", label: "CPU utilisation", unit: "%" },
  { key: "memory.usedPercent", label: "Memory used", unit: "%" },
  { key: "memory.commitPercent", label: "Commit charge", unit: "%" },
  { key: "gpu.maxUtil", label: "GPU utilisation", unit: "%" },
  { key: "gpu.maxTemp", label: "GPU temperature", unit: "°C" },
  { key: "disk.active", label: "Disk active time", unit: "%" },
  { key: "power.battery", label: "Battery charge", unit: "%" },
];

export function describeTrigger(t: Trigger): string {
  switch (t.type) {
    case "schedule":
      return `On schedule (${t.cron})`;
    case "interval":
      return `Every ${t.minutes} min`;
    case "app_start":
      return "When Maroon's Personal starts";
    case "process_started":
      return `When ${t.name} starts`;
    case "process_stopped":
      return `When ${t.name} stops`;
    case "folder_changed":
      return `When ${t.path} changes`;
    case "metric":
      return `When ${METRICS.find((m) => m.key === t.key)?.label ?? t.key} is ${t.op} ${t.value} for ${t.for_secs} s`;
    case "battery_below":
      return `When battery drops below ${t.percent}% on battery`;
    case "network_connected":
      return "When the network connects";
    case "network_disconnected":
      return "When the network disconnects";
    case "alert_fired":
      return t.alert_id ? `When alert “${t.alert_id}” fires` : "When any alert fires";
    case "manual":
      return "Only when run by hand";
  }
}

export function describeAction(a: ActionSpec): string {
  switch (a.type) {
    case "notify":
      return `Notify “${a.title}”`;
    case "launch_url":
      return `Open ${a.url}`;
    case "launch_app":
      return `Start ${a.path.split("\\").pop()}`;
    case "switch_profile":
      return `Switch to profile ${a.profile_id}`;
    case "organize_files":
      return `${a.mode === "move" ? "Move" : "Copy"} files in ${a.folder} by ${a.by === "type" ? "type" : a.by === "month" ? "month" : `pattern ${a.pattern} → ${a.target}`}`;
    case "end_process":
      return `Ask to end ${a.name}`;
    case "log":
      return `Log “${a.message}”`;
    case "generate_report":
      return `Generate ${a.kind} report`;
  }
}
