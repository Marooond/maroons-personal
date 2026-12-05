// Command palette registry. Pages register extra items (processes, apps, games)
// while mounted; global items are registered by the shell.
import { create } from "zustand";
import type { LucideIcon } from "lucide-react";

export interface PaletteItem {
  id: string;
  title: string;
  group: string;
  icon?: LucideIcon;
  keywords?: string;
  hint?: string;
  run: () => void;
}

interface PaletteState {
  open: boolean;
  sources: Record<string, PaletteItem[]>;
  setOpen: (v: boolean) => void;
  register: (source: string, items: PaletteItem[]) => void;
  unregister: (source: string) => void;
}

export const usePalette = create<PaletteState>((set) => ({
  open: false,
  sources: {},
  setOpen: (open) => set({ open }),
  register: (source, items) => set((s) => ({ sources: { ...s.sources, [source]: items } })),
  unregister: (source) =>
    set((s) => {
      const { [source]: _, ...rest } = s.sources;
      return { sources: rest };
    }),
}));

/** Simple fuzzy score: all query words must appear; earlier/prefix matches score higher. */
export function score(item: PaletteItem, q: string): number {
  if (!q) return 1;
  const hay = `${item.title} ${item.group} ${item.keywords ?? ""}`.toLowerCase();
  let total = 0;
  for (const w of q.toLowerCase().split(/\s+/).filter(Boolean)) {
    const i = hay.indexOf(w);
    if (i < 0) return 0;
    total += 10 - Math.min(9, i / 4) + (item.title.toLowerCase().startsWith(w) ? 10 : 0);
  }
  return total;
}
