import { describe, expect, it } from "vitest";
import type { LogEntry } from "@/lib/types";
import { canUndo } from "./undo";

const entry = (kind: string, ok: boolean, result: unknown): LogEntry => ({ id: 1, ts: 0, kind, summary: "", ok, details: { result } }) as LogEntry;

describe("undo", () => {
  it("offers undo only for recycled removals that removed something", () => {
    expect(canUndo(entry("cleanup.run", true, { removed: [["C:\\t\\a.tmp", 5]], permanent: false }))).toBe(true);
    expect(canUndo(entry("files.delete", true, { removed: [["C:\\x.jpg", 5]] }))).toBe(true);
    expect(canUndo(entry("cleanup.run", true, { removed: [["C:\\t\\a.tmp", 5]], permanent: true }))).toBe(false);
    expect(canUndo(entry("cleanup.run", true, { removed: [] }))).toBe(false);
    expect(canUndo(entry("cleanup.run", false, { removed: [["a", 1]] }))).toBe(false);
    expect(canUndo(entry("cleanup.empty_recycle_bin", true, { removed: [["a", 1]] }))).toBe(false);
  });
});