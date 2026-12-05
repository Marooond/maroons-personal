// Forwards frontend errors into the Rust rolling log. Nothing leaves the PC.
import { inTauri, invoke } from "./ipc";

export function logToBackend(level: "error" | "warn" | "info", message: string, context?: unknown) {
  if (!inTauri) return;
  const ctx = context === undefined ? undefined : typeof context === "string" ? context : safeJson(context);
  invoke("log_frontend", { level, message, context: ctx }).catch(() => {});
}

function safeJson(v: unknown): string {
  try {
    if (v instanceof Error) return `${v.name}: ${v.message}\n${v.stack ?? ""}`;
    return JSON.stringify(v);
  } catch {
    return String(v);
  }
}

export function installGlobalErrorHandlers() {
  window.addEventListener("error", (e) => logToBackend("error", `window.onerror: ${e.message}`, e.error ?? `${e.filename}:${e.lineno}`));
  window.addEventListener("unhandledrejection", (e) => logToBackend("error", "unhandled promise rejection", e.reason));
}
