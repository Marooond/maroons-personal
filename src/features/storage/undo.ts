import type { LogEntry } from "@/lib/types";

/** The result a file removal writes to the event log. */
export type Removal = {
  removed?: [string, number][];
  permanent?: boolean;
  safetyNet?: [string, number][];
  measuredFreeSpaceChange?: number | null;
  estimatedBytes?: number;
  skippedInUse?: number;
};

/** Recycled (not permanently deleted) file removals can be put back. */
export function canUndo(e: LogEntry): boolean {
  const r = (e.details as { result?: Removal } | null)?.result;
  return e.ok && (e.kind === "cleanup.run" || e.kind === "files.delete") && !!r && r.permanent !== true && (r.removed?.length ?? 0) > 0;
}