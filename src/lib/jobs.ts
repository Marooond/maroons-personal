// Background jobs started by the backend (scans, diagnostics). Progress arrives
// as `job-progress` events; no polling.
import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { inTauri, invoke } from "./ipc";

export type JobState<R = unknown, P = unknown> =
  | { state: "idle" }
  | { state: "running"; progress: P | null }
  | { state: "done"; result: R }
  | { state: "failed"; error: string }
  | { state: "cancelled" };

interface JobEvent {
  id: string;
  kind: string;
  state: "running" | "done" | "failed" | "cancelled";
  progress?: unknown;
  result?: unknown;
  error?: string;
}

export function useJob<R = unknown, P = unknown>(id: string | null): JobState<R, P> {
  const [st, setSt] = useState<JobState<R, P>>({ state: "idle" });
  useEffect(() => {
    if (!id || !inTauri) {
      setSt({ state: "idle" });
      return;
    }
    setSt({ state: "running", progress: null });
    let off: (() => void) | undefined;
    let alive = true;
    void listen<JobEvent>("job-progress", (e) => {
      if (e.payload.id !== id) return;
      const p = e.payload;
      if (p.state === "running") setSt({ state: "running", progress: (p.progress ?? null) as P });
      else if (p.state === "done") setSt({ state: "done", result: p.result as R });
      else if (p.state === "failed") setSt({ state: "failed", error: p.error ?? "failed" });
      else setSt({ state: "cancelled" });
    }).then((u) => {
      if (alive) off = u;
      else u();
    });
    // The job may have finished before we subscribed.
    invoke<{ state: { state: string; result?: R; error?: string; progress?: P } }>("get_job", { id })
      .then((j) => {
        const s = j.state;
        if (s.state === "done") setSt({ state: "done", result: s.result as R });
        else if (s.state === "failed") setSt({ state: "failed", error: s.error ?? "failed" });
        else if (s.state === "cancelled") setSt({ state: "cancelled" });
      })
      .catch(() => {});
    return () => {
      alive = false;
      off?.();
    };
  }, [id]);
  return st;
}

export const cancelJob = (id: string) => invoke("cancel_job", { id }).catch(() => {});

/** Resolves with a job's result once it finishes (rejects if it fails or is cancelled). */
export function awaitJob<R>(id: string): Promise<R> {
  return new Promise<R>((resolve, reject) => {
    let done = false;
    let off: (() => void) | undefined;
    const finish = (s: { state: string; result?: unknown; error?: string }) => {
      if (done || s.state === "running") return;
      done = true;
      off?.();
      if (s.state === "done") resolve(s.result as R);
      else reject(new Error(s.error ?? s.state));
    };
    void listen<JobEvent>("job-progress", (e) => e.payload.id === id && finish(e.payload)).then((u) => {
      if (done) u();
      else off = u;
    });
    invoke<{ state: { state: string; result?: R; error?: string } }>("get_job", { id })
      .then((j) => finish(j.state))
      .catch(() => {});
  });
}
