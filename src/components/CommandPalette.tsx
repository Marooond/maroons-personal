import { useEffect, useMemo, useRef, useState } from "react";
import { Dialog } from "radix-ui";
import { Search } from "lucide-react";
import { usePalette, score, type PaletteItem } from "@/lib/palette";
import { cx, Kbd } from "./ui";

export function CommandPalette() {
  const { open, setOpen, sources } = usePalette();
  const [q, setQ] = useState("");
  const [idx, setIdx] = useState(0);
  const listRef = useRef<HTMLUListElement>(null);

  const items = useMemo(() => {
    const all: PaletteItem[] = Object.values(sources).flat();
    return all
      .map((i) => ({ i, s: score(i, q) }))
      .filter((x) => x.s > 0)
      .sort((a, b) => b.s - a.s)
      .slice(0, 60)
      .map((x) => x.i);
  }, [sources, q]);

  useEffect(() => setIdx(0), [q, open]);
  useEffect(() => {
    if (!open) setQ("");
  }, [open]);
  useEffect(() => {
    listRef.current?.querySelector(`[data-idx="${idx}"]`)?.scrollIntoView({ block: "nearest" });
  }, [idx]);

  const run = (item: PaletteItem | undefined) => {
    if (!item) return;
    setOpen(false);
    setTimeout(item.run, 0);
  };

  return (
    <Dialog.Root open={open} onOpenChange={setOpen}>
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 z-50 bg-black/50" />
        <Dialog.Content
          aria-describedby={undefined}
          className="fixed left-1/2 top-[14%] z-50 w-[640px] max-w-[92vw] -translate-x-1/2 overflow-hidden rounded-2xl border border-border bg-panel shadow-2xl"
          onKeyDown={(e) => {
            if (e.key === "ArrowDown") {
              e.preventDefault();
              setIdx((i) => Math.min(items.length - 1, i + 1));
            } else if (e.key === "ArrowUp") {
              e.preventDefault();
              setIdx((i) => Math.max(0, i - 1));
            } else if (e.key === "Enter") {
              e.preventDefault();
              run(items[idx]);
            }
          }}
        >
          <Dialog.Title className="sr-only">Command palette</Dialog.Title>
          <div className="flex items-center gap-3 border-b border-border px-4">
            <Search className="size-4 text-muted" aria-hidden />
            <input
              autoFocus
              value={q}
              onChange={(e) => setQ(e.target.value)}
              placeholder="Jump to a page, process, app, game, setting or action…"
              aria-label="Search commands"
              aria-controls="palette-list"
              aria-activedescendant={items[idx] ? `pal-${items[idx]!.id}` : undefined}
              className="h-12 flex-1 bg-transparent text-sm text-text outline-none placeholder:text-muted selectable"
            />
            <Kbd>Esc</Kbd>
          </div>
          <ul id="palette-list" ref={listRef} role="listbox" className="max-h-[50vh] overflow-y-auto p-2">
            {items.length === 0 && <li className="px-3 py-6 text-center text-sm text-muted">No matches</li>}
            {items.map((item, i) => {
              const Icon = item.icon;
              return (
                <li
                  key={item.id}
                  id={`pal-${item.id}`}
                  data-idx={i}
                  role="option"
                  aria-selected={i === idx}
                  onMouseEnter={() => setIdx(i)}
                  onClick={() => run(item)}
                  className={cx("flex cursor-pointer items-center gap-3 rounded-lg px-3 py-2 text-sm", i === idx ? "bg-hover text-text" : "text-muted")}
                >
                  {Icon && <Icon className="size-4 shrink-0" aria-hidden />}
                  <span className="flex-1 truncate text-text">{item.title}</span>
                  {item.hint && <span className="text-xs text-muted">{item.hint}</span>}
                  <span className="text-[11px] uppercase tracking-wide text-muted">{item.group}</span>
                </li>
              );
            })}
          </ul>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
