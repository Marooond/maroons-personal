// Provenance: every metric shows where it came from and whether it is live.
import { Popover } from "radix-ui";
import { AlertTriangle, CircleSlash, Clock, Info, Radio, ShieldAlert, FlaskConical } from "lucide-react";
import { STATUS_DESCRIPTION, STATUS_LABEL, type DataStatus, type Reading } from "@/lib/reading";
import { ago } from "@/lib/format";
import { cx, Tip } from "./ui";

const STYLE: Record<DataStatus, string> = {
  live: "text-ok border-ok/40 bg-ok/10",
  cached: "text-warn border-warn/40 bg-warn/10",
  unavailable: "text-muted border-border bg-hover",
  unsupported: "text-muted border-border bg-hover",
  permission_required: "text-warn border-warn/40 bg-warn/10",
  error: "text-crit border-crit/40 bg-crit/10",
  simulated: "text-warn border-warn/60 bg-warn/15",
};

const ICON: Record<DataStatus, typeof Radio> = {
  live: Radio,
  cached: Clock,
  unavailable: CircleSlash,
  unsupported: CircleSlash,
  permission_required: ShieldAlert,
  error: AlertTriangle,
  simulated: FlaskConical,
};

/** Status chip: colour + icon + text (never colour alone). */
export function StatusChip({ reading, now }: { reading: Pick<Reading<unknown>, "status" | "source" | "note" | "sampledAt">; now?: number }) {
  const s = reading.status;
  const Icon = ICON[s];
  const label = s === "cached" ? `CACHED ${ago(reading.sampledAt, now)}` : STATUS_LABEL[s];
  const tip = (
    <div className="space-y-1">
      <div className="font-semibold">{STATUS_DESCRIPTION[s]}</div>
      {reading.note && <div>{reading.note}</div>}
      <div className="text-muted break-all">Source: {reading.source}</div>
    </div>
  );
  return (
    <Tip label={tip}>
      <span
        tabIndex={0}
        role="status"
        aria-label={`${STATUS_LABEL[s]}${reading.note ? `: ${reading.note}` : ""}. Source ${reading.source}`}
        data-status={s}
        className={cx("inline-flex items-center gap-1 rounded-full border px-1.5 py-0.5 text-[10px] font-semibold tracking-wide", STYLE[s])}
      >
        <Icon className="size-3" aria-hidden />
        {label}
      </span>
    </Tip>
  );
}

/** "How is this measured?" popover with the exact source. */
export function HowMeasured({ title, sources, explanation }: { title: string; sources: string[]; explanation?: string }) {
  return (
    <Popover.Root>
      <Popover.Trigger asChild>
        <button aria-label={`How is ${title} measured?`} className="rounded-md p-1 text-muted hover:text-text hover:bg-hover">
          <Info className="size-3.5" aria-hidden />
        </button>
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Content sideOffset={6} className="z-50 w-80 rounded-xl border border-border bg-panel-2 p-4 text-xs text-text shadow-2xl">
          <div className="mb-2 text-sm font-semibold">How is {title.toLowerCase()} measured?</div>
          {explanation && <p className="mb-2 text-muted">{explanation}</p>}
          <ul className="space-y-1">
            {[...new Set(sources)].map((s) => (
              <li key={s} className="num break-all rounded-md bg-hover px-2 py-1 selectable">
                {s}
              </li>
            ))}
          </ul>
          <Popover.Arrow className="fill-[var(--mp-border)]" />
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  );
}

/** A value, or a reasoned N/A when the reading has no value. */
export function ReadingValue<T>({ reading, format, className }: { reading: Reading<T> | undefined | null; format: (v: T) => string; className?: string }) {
  if (!reading) return <span className={cx("num text-muted", className)}>…</span>;
  if (reading.value === null || reading.value === undefined) {
    return (
      <Tip label={reading.note ?? STATUS_DESCRIPTION[reading.status]}>
        <span tabIndex={0} className={cx("num text-muted", className)} aria-label={`Not available: ${reading.note ?? ""}`}>
          N/A
        </span>
      </Tip>
    );
  }
  return <span className={cx("num whitespace-nowrap", className)}>{format(reading.value)}</span>;
}
