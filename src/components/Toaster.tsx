import { CheckCircle2, AlertTriangle, Info, XCircle, X } from "lucide-react";
import { useToasts, type ToastKind } from "@/lib/toast";
import { cx } from "./ui";

const ICON: Record<ToastKind, typeof Info> = { success: CheckCircle2, error: XCircle, info: Info, warn: AlertTriangle };
const TONE: Record<ToastKind, string> = { success: "text-ok", error: "text-crit", info: "text-accent", warn: "text-warn" };

export function Toaster() {
  const { toasts, dismiss } = useToasts();
  return (
    <div className="pointer-events-none fixed bottom-4 right-4 z-[70] flex w-96 flex-col gap-2" aria-live="polite" aria-relevant="additions">
      {toasts.map((t) => {
        const Icon = ICON[t.kind];
        return (
          <div key={t.id} role={t.kind === "error" ? "alert" : "status"} className="pointer-events-auto flex gap-3 rounded-xl border border-border bg-panel-2 p-3 shadow-2xl">
            <Icon className={cx("mt-0.5 size-4 shrink-0", TONE[t.kind])} aria-hidden />
            <div className="min-w-0 flex-1">
              <div className="text-sm font-semibold">{t.title}</div>
              {t.body && <div className="mt-0.5 break-words text-xs text-muted selectable">{t.body}</div>}
              {t.action && (
                <button className="mt-2 text-xs font-semibold text-accent hover:underline" onClick={t.action.run}>
                  {t.action.label}
                </button>
              )}
            </div>
            <button aria-label="Dismiss notification" className="text-muted hover:text-text" onClick={() => dismiss(t.id)}>
              <X className="size-4" />
            </button>
          </div>
        );
      })}
    </div>
  );
}
