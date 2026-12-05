// Alert bell in the status bar: active alerts + items waiting for approval,
// with a popover. Critical alerts are also announced to screen readers.
import { useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import { Popover } from "radix-ui";
import { Bell } from "lucide-react";
import { listen } from "@tauri-apps/api/event";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { inTauri, invoke } from "./ipc";
import { cx } from "@/components/ui";
import * as f from "./format";

interface AlertEv {
  ruleId: string;
  name: string;
  fired: boolean;
  severity: "warning" | "critical";
  message: string;
  at: number;
}

export function useAlertsSummary() {
  const qc = useQueryClient();
  const navigate = useNavigate();
  const [announce, setAnnounce] = useState("");
  const active = useQuery({ queryKey: ["alert-rules"], queryFn: () => invoke<{ active: string[] }>("list_alert_rules"), enabled: inTauri, refetchInterval: 15000 });
  const pending = useQuery({ queryKey: ["pending"], queryFn: () => invoke<unknown[]>("get_pending"), enabled: inTauri, refetchInterval: 15000 });
  const hist = useQuery({ queryKey: ["alert-history-mini"], queryFn: () => invoke<{ id: number; firedAt: number; resolvedAt: number | null; severity: string; message: string }[]>("get_alert_history", { limit: 8 }), enabled: inTauri, refetchInterval: 15000 });
  useEffect(() => {
    if (!inTauri) return;
    const subs = [
      listen<AlertEv>("alert", (e) => {
        qc.invalidateQueries({ queryKey: ["alert-rules"] });
        qc.invalidateQueries({ queryKey: ["alert-history-mini"] });
        if (e.payload.fired && e.payload.severity === "critical") setAnnounce(`Critical alert: ${e.payload.message}`);
      }),
      listen("automation-pending", () => qc.invalidateQueries({ queryKey: ["pending"] })),
    ];
    return () => subs.forEach((p) => void p.then((u) => u()));
  }, [qc]);
  const n = (active.data?.active.length ?? 0) + (pending.data?.length ?? 0);
  return (
    <>
      <div aria-live="assertive" className="sr-only">
        {announce}
      </div>
      <Popover.Root>
        <Popover.Trigger asChild>
          <button aria-label={`Alerts: ${active.data?.active.length ?? 0} active, ${pending.data?.length ?? 0} waiting for you`} className="relative rounded-lg p-1.5 text-muted hover:bg-hover hover:text-text">
            <Bell className="size-4" />
            {n > 0 && <span className="absolute -right-0.5 -top-0.5 grid size-4 place-items-center rounded-full bg-warn text-[10px] font-bold text-black">{n}</span>}
          </button>
        </Popover.Trigger>
        <Popover.Portal>
          <Popover.Content align="end" sideOffset={8} className="z-50 w-96 rounded-xl border border-border bg-panel-2 p-3 text-xs shadow-2xl">
            <div className="mb-2 text-sm font-semibold">Alerts</div>
            {(pending.data?.length ?? 0) > 0 && (
              <button className="mb-2 w-full rounded-lg bg-warn/10 p-2 text-left text-warn hover:bg-warn/20" onClick={() => navigate("/automation")}>
                {pending.data!.length} automation item(s) waiting for your approval →
              </button>
            )}
            {hist.data?.length ? (
              <ul className="space-y-1">
                {hist.data.map((h) => (
                  <li key={h.id} className="flex justify-between gap-2">
                    <span className={cx(h.resolvedAt ? "text-muted" : h.severity === "critical" ? "text-crit" : "text-warn")}>{h.message}</span>
                    <span className="whitespace-nowrap text-muted">{f.ago(h.firedAt)}</span>
                  </li>
                ))}
              </ul>
            ) : (
              <p className="text-muted">No alerts. Thresholds are in Automation → Alerts.</p>
            )}
            <button className="mt-3 text-accent hover:underline" onClick={() => navigate("/automation?tab=alerts")}>
              Manage alerts →
            </button>
          </Popover.Content>
        </Popover.Portal>
      </Popover.Root>
    </>
  );
}
