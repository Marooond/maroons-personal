// Small, accessible UI primitives built on Radix.
import { forwardRef, type ButtonHTMLAttributes, type ReactNode } from "react";
import { Switch as RSwitch, Tooltip as RTooltip, Tabs as RTabs } from "radix-ui";
import { Loader2 } from "lucide-react";

export function cx(...c: (string | false | null | undefined)[]) {
  return c.filter(Boolean).join(" ");
}

type Variant = "primary" | "secondary" | "ghost" | "danger";

const VARIANTS: Record<Variant, string> = {
  primary: "bg-accent-fill text-on-accent hover:brightness-110 border border-transparent",
  secondary: "bg-panel-2 text-text border border-border hover:bg-hover",
  ghost: "bg-transparent text-text hover:bg-hover border border-transparent",
  danger: "bg-crit/15 text-crit border border-crit/50 hover:bg-crit/25",
};

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: Variant;
  size?: "sm" | "md";
  loading?: boolean;
  icon?: ReactNode;
}

export const Button = forwardRef<HTMLButtonElement, ButtonProps>(function Button(
  { variant = "secondary", size = "md", loading, icon, className, children, disabled, ...rest },
  ref,
) {
  return (
    <button
      ref={ref}
      className={cx(
        "inline-flex items-center justify-center gap-2 rounded-[10px] font-medium mp-transition disabled:opacity-50 disabled:cursor-not-allowed whitespace-nowrap",
        size === "sm" ? "h-8 px-3 text-[13px]" : "h-9 px-4 text-sm",
        VARIANTS[variant],
        className,
      )}
      disabled={disabled || loading}
      aria-busy={loading || undefined}
      {...rest}
    >
      {loading ? <Loader2 className="size-4 animate-spin" aria-hidden /> : icon}
      {children}
    </button>
  );
});

/** A control that is not implemented yet: shown disabled with a "Coming in M#" tooltip. */
export function ComingSoon({ milestone, children }: { milestone: string; children: ReactNode }) {
  return (
    <Tip label={`Coming in ${milestone}`}>
      <span tabIndex={0} className="inline-flex">
        <Button disabled aria-disabled>
          {children}
        </Button>
      </span>
    </Tip>
  );
}

export function Panel({ className, children, title, actions, ...rest }: { className?: string; children: ReactNode; title?: ReactNode; actions?: ReactNode; ref?: React.Ref<HTMLElement> } & Omit<React.HTMLAttributes<HTMLElement>, "title">) {
  return (
    <section className={cx("bg-panel border border-border rounded-[14px]", className)} {...rest}>
      {(title || actions) && (
        <header className="flex items-center justify-between gap-3 px-4 pt-3 pb-2">
          {title && <h2 className="text-sm font-semibold text-text">{title}</h2>}
          {actions && <div className="flex items-center gap-2">{actions}</div>}
        </header>
      )}
      <div className={cx(title || actions ? "px-4 pb-4" : "p-4")}>{children}</div>
    </section>
  );
}

export function Tip({ label, children, side = "top" }: { label: ReactNode; children: ReactNode; side?: "top" | "bottom" | "left" | "right" }) {
  return (
    <RTooltip.Root delayDuration={250}>
      <RTooltip.Trigger asChild>{children}</RTooltip.Trigger>
      <RTooltip.Portal>
        <RTooltip.Content
          side={side}
          sideOffset={6}
          className="z-50 max-w-xs rounded-lg border border-border bg-panel-2 px-3 py-2 text-xs text-text shadow-xl"
        >
          {label}
          <RTooltip.Arrow className="fill-[var(--mp-border)]" />
        </RTooltip.Content>
      </RTooltip.Portal>
    </RTooltip.Root>
  );
}

export function Toggle({ checked, onChange, label, description, disabled }: { checked: boolean; onChange: (v: boolean) => void; label: string; description?: ReactNode; disabled?: boolean }) {
  const id = `sw-${label.replace(/\W+/g, "-").toLowerCase()}`;
  return (
    <div className="flex items-start justify-between gap-6 py-2">
      <div>
        <label htmlFor={id} className="text-sm text-text">
          {label}
        </label>
        {description && <p className="text-xs text-muted mt-0.5">{description}</p>}
      </div>
      <RSwitch.Root
        id={id}
        checked={checked}
        disabled={disabled}
        onCheckedChange={onChange}
        className="relative h-6 w-11 shrink-0 rounded-full border border-border bg-panel-2 data-[state=checked]:bg-accent-fill mp-transition disabled:opacity-50"
      >
        <RSwitch.Thumb className="block size-[18px] translate-x-[3px] rounded-full bg-text data-[state=checked]:translate-x-[22px] data-[state=checked]:bg-on-accent mp-transition" />
      </RSwitch.Root>
    </div>
  );
}

export function Select<T extends string>({ value, onChange, options, label, className }: { value: T; onChange: (v: T) => void; options: { value: T; label: string }[]; label: string; className?: string }) {
  return (
    <label className={cx("flex flex-col gap-1 text-xs text-muted", className)}>
      {label}
      <select
        value={value}
        onChange={(e) => onChange(e.target.value as T)}
        className="h-9 rounded-[10px] border border-border bg-panel-2 px-3 text-sm text-text"
      >
        {options.map((o) => (
          <option key={o.value} value={o.value}>
            {o.label}
          </option>
        ))}
      </select>
    </label>
  );
}

export function Input({ label, className, ...rest }: React.InputHTMLAttributes<HTMLInputElement> & { label?: string }) {
  const input = (
    <input
      {...rest}
      className={cx("h-9 rounded-[10px] border border-border bg-panel-2 px-3 text-sm text-text placeholder:text-muted selectable", className)}
    />
  );
  if (!label) return input;
  return (
    <label className="flex flex-col gap-1 text-xs text-muted">
      {label}
      {input}
    </label>
  );
}

export function Kbd({ children }: { children: ReactNode }) {
  return <kbd className="num rounded-md border border-border bg-panel-2 px-1.5 py-0.5 text-[11px] text-muted">{children}</kbd>;
}

export function Tabs({ value, onChange, tabs, children }: { value: string; onChange: (v: string) => void; tabs: { value: string; label: string }[]; children: ReactNode }) {
  return (
    <RTabs.Root value={value} onValueChange={onChange}>
      <RTabs.List className="mb-4 flex gap-1 border-b border-border" aria-label="Sections">
        {tabs.map((t) => (
          <RTabs.Trigger
            key={t.value}
            value={t.value}
            className="-mb-px border-b-2 border-transparent px-3 py-2 text-sm text-muted hover:text-text data-[state=active]:border-accent data-[state=active]:text-text"
          >
            {t.label}
          </RTabs.Trigger>
        ))}
      </RTabs.List>
      {children}
    </RTabs.Root>
  );
}

export const TabPanel = RTabs.Content;

export function Bar({ value, max = 100, tone = "accent", label }: { value: number | null; max?: number; tone?: "accent" | "ok" | "warn" | "crit"; label: string }) {
  const p = value === null ? 0 : Math.max(0, Math.min(100, (value / max) * 100));
  const color = { accent: "bg-accent", ok: "bg-ok", warn: "bg-warn", crit: "bg-crit" }[tone];
  return (
    <div role="meter" aria-label={label} aria-valuemin={0} aria-valuemax={max} aria-valuenow={value ?? undefined} className="h-1.5 w-full overflow-hidden rounded-full bg-hover">
      <div className={cx("h-full rounded-full mp-transition", color)} style={{ width: `${p}%` }} />
    </div>
  );
}

export function toneFor(v: number | null | undefined, warn: number, crit: number): "accent" | "warn" | "crit" {
  if (v === null || v === undefined) return "accent";
  if (v >= crit) return "crit";
  if (v >= warn) return "warn";
  return "accent";
}
