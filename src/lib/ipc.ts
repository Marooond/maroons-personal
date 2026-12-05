import { invoke as tauriInvoke } from "@tauri-apps/api/core";

/** Error shape returned by Rust commands (`AppError`). */
export interface AppError {
  kind: "not_found" | "permission_required" | "refused" | "invalid" | "unsupported" | "cancelled" | "internal";
  message: string;
}

export function isAppError(e: unknown): e is AppError {
  return typeof e === "object" && e !== null && "kind" in e && "message" in e;
}

export function errorMessage(e: unknown): string {
  if (isAppError(e)) {
    if (e.kind === "permission_required") return `Requires administrator: ${e.message}`;
    return e.message;
  }
  if (e instanceof Error) return e.message;
  return String(e);
}

/** True when running inside the Tauri shell (false in unit tests / plain browser). */
export const inTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

export async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!inTauri) throw { kind: "unsupported", message: "Not running inside the desktop app" } satisfies AppError;
  try {
    return await tauriInvoke<T>(cmd, args);
  } catch (e) {
    if (isAppError(e)) throw e;
    throw { kind: "internal", message: typeof e === "string" ? e : errorMessage(e) } satisfies AppError;
  }
}
