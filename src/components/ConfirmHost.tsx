import { AlertDialog } from "radix-ui";
import { AlertTriangle, ArrowRight, CircleSlash } from "lucide-react";
import { cancelPending, confirmPending, useConfirm } from "@/lib/actions";
import { Button, cx } from "./ui";
import { bytes as fmtBytes } from "@/lib/format";

/** Renders the confirmation dialog for whatever action is pending. */
export function ConfirmHost() {
  const { pending, busy } = useConfirm();
  const p = pending?.issued.preview;
  return (
    <AlertDialog.Root open={!!pending} onOpenChange={(o) => !o && !busy && cancelPending()}>
      <AlertDialog.Portal>
        <AlertDialog.Overlay className="fixed inset-0 z-50 bg-black/55" />
        <AlertDialog.Content className="fixed left-1/2 top-1/2 z-50 max-h-[85vh] w-[560px] max-w-[94vw] -translate-x-1/2 -translate-y-1/2 overflow-y-auto rounded-2xl border border-border bg-panel p-6 shadow-2xl">
          {p && (
            <>
              <AlertDialog.Title className="mb-1 flex items-center gap-2 text-base font-semibold">
                {pending?.danger && <AlertTriangle className="size-5 text-warn" aria-hidden />}
                {p.title}
              </AlertDialog.Title>
              <AlertDialog.Description asChild>
                <div className="space-y-3 text-sm">
                  {p.target && (
                    <dl className="grid grid-cols-[90px_1fr] gap-x-3 gap-y-1 rounded-xl bg-panel-2 p-3 text-xs">
                      {p.target.name && (
                        <>
                          <dt className="text-muted">Name</dt>
                          <dd className="font-semibold">{p.target.name}</dd>
                        </>
                      )}
                      {p.target.pid !== undefined && (
                        <>
                          <dt className="text-muted">PID</dt>
                          <dd className="num">{p.target.pid}</dd>
                        </>
                      )}
                      {"exe" in p.target && (
                        <>
                          <dt className="text-muted">Path</dt>
                          <dd className="selectable break-all">{p.target.exe ?? "Not readable without administrator"}</dd>
                        </>
                      )}
                    </dl>
                  )}
                  {p.children && p.children.length > 0 && (
                    <div>
                      <div className="mb-1 text-xs text-muted">{typeof p.childrenLabel === "string" ? p.childrenLabel : `These child processes will also close (${p.children.length}):`}</div>
                      <ul className="max-h-32 overflow-y-auto rounded-xl bg-panel-2 p-2 text-xs">
                        {p.children.map((c) => (
                          <li key={c.pid} className="num">
                            {c.name} <span className="text-muted">PID {c.pid}</span>
                          </li>
                        ))}
                      </ul>
                    </div>
                  )}
                  {p.from !== undefined && p.to !== undefined && !p.diff && (
                    <div className="flex items-center gap-2 rounded-xl bg-panel-2 p-3">
                      <span className="text-muted">{String(p.from).replace(/_/g, " ")}</span>
                      <ArrowRight className="size-4 text-muted" aria-label="to" />
                      <span className="font-semibold">{String(p.to).replace(/_/g, " ")}</span>
                    </div>
                  )}
                  {p.diff && (
                    <table className="w-full text-xs">
                      <caption className="sr-only">Changes</caption>
                      <thead className="text-left text-muted">
                        <tr>
                          <th className="py-1 font-normal">Setting</th>
                          <th className="font-normal">Now</th>
                          <th className="font-normal">After</th>
                        </tr>
                      </thead>
                      <tbody>
                        {p.diff.map((d, i) => (
                          <tr key={i} className="border-t border-border/60 align-top">
                            <td className="py-1.5 pr-2">
                              {d.what}
                              {d.note && <div className="mt-0.5 text-[11px] text-muted">{d.note}</div>}
                            </td>
                            <td className="py-1.5 pr-2 text-muted">{d.from}</td>
                            <td className={cx("py-1.5", d.change ? "font-semibold text-accent" : "text-muted")}>
                              {!d.available ? (
                                <span className="inline-flex items-center gap-1">
                                  <CircleSlash className="size-3" aria-hidden /> not available
                                </span>
                              ) : d.change ? (
                                d.to
                              ) : (
                                "no change"
                              )}
                            </td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  )}
                  {Array.isArray(p.categories) && (
                    <table className="w-full text-xs">
                      <caption className="sr-only">Categories</caption>
                      <tbody>
                        {(p.categories as { name: string; files: number; bytes: number; whatYouLose: string }[]).map((c) => (
                          <tr key={c.name} className="border-t border-border/60 align-top">
                            <td className="py-1.5 pr-2">
                              {c.name}
                              <div className="text-[11px] text-muted">{c.whatYouLose}</div>
                            </td>
                            <td className="num whitespace-nowrap py-1.5 text-right">{c.files.toLocaleString()} files</td>
                            <td className="num whitespace-nowrap py-1.5 pl-3 text-right">{fmtBytes(c.bytes)}</td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  )}
                  {Array.isArray(p.files) && (
                    <ul className="max-h-40 overflow-y-auto rounded-xl bg-panel-2 p-2 text-[11px]">
                      {(p.files as { path: string; size: number | null }[]).slice(0, 100).map((x) => (
                        <li key={x.path} className="flex justify-between gap-3">
                          <span className="selectable truncate" title={x.path}>
                            {x.path}
                          </span>
                          {x.size ? <span className="num whitespace-nowrap text-muted">{fmtBytes(x.size)}</span> : null}
                        </li>
                      ))}
                      {(p.files as unknown[]).length > 100 && <li className="text-muted">…and {(p.files as unknown[]).length - 100} more</li>}
                    </ul>
                  )}
                  {typeof p.totalBytes === "number" && (
                    <p className="text-sm">
                      Total: <span className="num font-semibold">{fmtBytes(p.totalBytes)}</span>
                      {typeof p.files === "number" && <span className="text-muted"> in {(p.files as number).toLocaleString()} files</span>}
                    </p>
                  )}
                  {p.warning && <p className="text-xs text-warn">{p.warning}</p>}
                  {p.note && <p className="text-xs text-muted">{p.note}</p>}
                </div>
              </AlertDialog.Description>
              <div className="mt-5 flex justify-end gap-2">
                <AlertDialog.Cancel asChild>
                  <Button disabled={busy}>Cancel</Button>
                </AlertDialog.Cancel>
                <Button
                  variant={pending?.danger ? "danger" : "primary"}
                  loading={busy}
                  onClick={(e) => {
                    e.preventDefault();
                    void confirmPending();
                  }}
                  disabled={p.changes === 0}
                >
                  {p.changes === 0 ? "Nothing to change" : pending?.confirmLabel}
                </Button>
              </div>
            </>
          )}
        </AlertDialog.Content>
      </AlertDialog.Portal>
    </AlertDialog.Root>
  );
}
