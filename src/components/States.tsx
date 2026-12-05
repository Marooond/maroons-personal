import type { ReactNode } from "react";
import { AlertTriangle, Inbox, RotateCw, FileText } from "lucide-react";
import { Button, cx } from "./ui";
import { invoke } from "@/lib/ipc";

export function Skeleton({ className }: { className?: string }) {
  return <div className={cx("skeleton", className)} aria-hidden />;
}

export function LoadingBlock({ rows = 3, label = "Loading" }: { rows?: number; label?: string }) {
  return (
    <div role="status" aria-label={label} className="space-y-2">
      {Array.from({ length: rows }, (_, i) => (
        <Skeleton key={i} className="h-5 w-full" />
      ))}
    </div>
  );
}

export function EmptyState({ title, body, action, icon }: { title: string; body?: ReactNode; action?: ReactNode; icon?: ReactNode }) {
  return (
    <div className="flex flex-col items-center justify-center gap-2 py-10 text-center">
      <div className="text-muted" aria-hidden>
        {icon ?? <Inbox className="size-8" />}
      </div>
      <div className="text-sm font-semibold">{title}</div>
      {body && <div className="max-w-md text-xs text-muted">{body}</div>}
      {action && <div className="mt-2">{action}</div>}
    </div>
  );
}

export function ErrorState({ title = "Something went wrong", message, onRetry }: { title?: string; message: string; onRetry?: () => void }) {
  return (
    <div role="alert" className="flex flex-col items-center justify-center gap-2 rounded-xl border border-crit/40 bg-crit/5 py-8 text-center">
      <AlertTriangle className="size-7 text-crit" aria-hidden />
      <div className="text-sm font-semibold">{title}</div>
      <div className="max-w-lg text-xs text-muted selectable">{message}</div>
      <div className="mt-2 flex gap-2">
        {onRetry && (
          <Button size="sm" onClick={onRetry} icon={<RotateCw className="size-3.5" />}>
            Retry
          </Button>
        )}
        <Button size="sm" variant="ghost" onClick={() => invoke("open_log_folder").catch(() => {})} icon={<FileText className="size-3.5" />}>
          View log
        </Button>
      </div>
    </div>
  );
}
