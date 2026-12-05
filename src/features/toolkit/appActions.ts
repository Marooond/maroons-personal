// UI side of the whole-app actions. Each one prepares on the backend (validated
// preview + token) and runs only after the user confirms in ConfirmHost.
import { invoke } from "@/lib/ipc";
import { runAction, type Issued } from "@/lib/actions";
import type { AppGroup } from "./types";

const roots = (g: AppGroup) => g.roots.map((r) => ({ pid: r.pid, createTime: r.createTime }));

export const closeApp = (g: AppGroup) =>
  runAction(() => invoke<Issued>("prepare_close_app", { roots: roots(g), name: g.name }), { confirmLabel: "Close" });

export const endApp = (g: AppGroup) =>
  runAction(() => invoke<Issued>("prepare_end_app", { roots: roots(g), name: g.name }), { confirmLabel: "End app", danger: true });

export const restartApp = (g: AppGroup) =>
  runAction(() => invoke<Issued>("prepare_restart_app", { roots: roots(g), name: g.name }), { confirmLabel: "Restart" });

export const lowerPriority = (g: AppGroup) =>
  runAction(() => invoke<Issued>("prepare_app_priority", { roots: roots(g), name: g.name, priority: "below_normal" }), { confirmLabel: "Lower priority" });

export const revealApp = (g: AppGroup) => {
  const r = g.roots[0];
  return r ? invoke("reveal_process", { pid: r.pid, createTime: r.createTime }) : Promise.resolve();
};

/** Why an app can't be acted on, or null. */
export function blockedReason(g: AppGroup): string | null {
  if (g.protectedReason) return `Protected: ${g.protectedReason}`;
  if (g.roots.length === 0) return "No top process found";
  return null;
}

/** Opens the AI page with a question about this app (still previewed before anything is sent). */
export function askAiPath(g: AppGroup, about: string): string {
  const q = `Why might ${g.name} be using ${about} on my PC, and what can I safely do about it?`;
  return `/ai?intent=troubleshoot&q=${encodeURIComponent(q)}`;
}
