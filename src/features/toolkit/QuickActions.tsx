// Quick Actions: one-click entry points that still go through the normal
// preview → confirm flow. Shown on Overview and in the tray menu.
import { useEffect, useState } from "react";
import { DropdownMenu } from "radix-ui";
import { listen } from "@tauri-apps/api/event";
import { useQuery } from "@tanstack/react-query";
import { Brush, ChevronDown, Globe, Gauge, RefreshCw, Trash2, XCircle } from "lucide-react";
import { Button } from "@/components/ui";
import { errorMessage, inTauri, invoke } from "@/lib/ipc";
import { runAction, type Issued } from "@/lib/actions";
import { awaitJob } from "@/lib/jobs";
import { toast } from "@/lib/toast";
import { bytes } from "@/lib/format";
import { closeApp } from "./appActions";
import type { AppGroup } from "./types";

export type QuickId = "clean" | "bin" | "heaviest" | "explorer" | "dns";

/** Shape of the `start_cleanup_preview` job result (see commands/storage.rs). */
interface CleanupPreviewResult {
  categories: { category: { id: string; name: string; tier: string }; available: boolean; files: number; bytes: number }[];
}

/** The safe-tier categories worth cleaning from a preview (available, non-empty). */
export function safeCategories(r: CleanupPreviewResult): string[] {
  return r.categories.filter((p) => p.category.tier === "safe" && p.available && p.files > 0).map((p) => p.category.id);
}

export async function runQuick(id: QuickId): Promise<void> {
  try {
    switch (id) {
      case "clean": {
        toast.info("Looking for safe junk…", "Temp files, caches and crash dumps. Nothing is removed until you confirm.");
        const jobId = await invoke<string>("start_cleanup_preview");
        const r = await awaitJob<CleanupPreviewResult>(jobId);
        const cats = safeCategories(r);
        if (cats.length === 0) {
          toast.success("Nothing to clean", "No safe junk was found (browser caches are skipped while the browser is open).");
          return;
        }
        await runAction(() => invoke<Issued>("prepare_cleanup", { previewId: jobId, categories: cats, permanent: false }), { confirmLabel: "Move to Recycle Bin" });
        return;
      }
      case "bin":
        await runAction(() => invoke<Issued>("prepare_empty_recycle_bin"), { confirmLabel: "Empty Recycle Bin", danger: true });
        return;
      case "heaviest": {
        const g = await invoke<AppGroup | null>("get_heaviest_app");
        if (!g) {
          toast.info("No open app to close", "Only apps with a window are offered here.");
          return;
        }
        toast.info(`Heaviest app: ${g.name}`, `${bytes(g.privateWs)} of RAM across ${g.processCount} process(es).`);
        await closeApp(g);
        return;
      }
      case "explorer":
        await runAction(() => invoke<Issued>("prepare_restart_explorer"), { confirmLabel: "Restart Explorer" });
        return;
      case "dns":
        await runAction(() => invoke<Issued>("prepare_flush_dns"), { confirmLabel: "Flush DNS" });
        return;
    }
  } catch (e) {
    toast.error("Quick action failed", errorMessage(e));
  }
}

/** Tray menu → the same flows, inside the (now shown) main window. */
export function useTrayQuick() {
  useEffect(() => {
    if (!inTauri) return;
    const un = listen<QuickId>("tray-quick", (e) => void runQuick(e.payload));
    return () => void un.then((f) => f());
  }, []);
}

const ITEMS: { id: QuickId; label: string; icon: typeof Brush; hint: string }[] = [
  { id: "clean", label: "Clean safe junk", icon: Brush, hint: "Temp files, caches and crash dumps → Recycle Bin, after a preview" },
  { id: "bin", label: "Empty Recycle Bin", icon: Trash2, hint: "Shows the size first; permanent" },
  { id: "heaviest", label: "Close heaviest app…", icon: XCircle, hint: "Asks the app using the most memory to close (it can save first)" },
  { id: "explorer", label: "Restart Explorer", icon: RefreshCw, hint: "Fixes a frozen taskbar or Start menu" },
  { id: "dns", label: "Flush DNS", icon: Globe, hint: "Clears cached website addresses" },
];

function ProfileMenu() {
  const q = useQuery({ queryKey: ["profiles"], queryFn: () => invoke<{ profiles: { id: string; name: string }[] }>("list_profiles"), enabled: inTauri });
  return (
    <DropdownMenu.Root>
      <DropdownMenu.Trigger asChild>
        <Button size="sm" icon={<Gauge className="size-4" />}>
          Switch profile <ChevronDown className="size-3" aria-hidden />
        </Button>
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content align="start" sideOffset={4} className="z-50 min-w-48 rounded-xl border border-border bg-panel p-1 shadow-xl">
          {(q.data?.profiles ?? []).map((p) => (
            <DropdownMenu.Item
              key={p.id}
              className="cursor-pointer rounded-lg px-3 py-1.5 text-sm outline-none data-[highlighted]:bg-panel-2"
              onSelect={() => void runAction(() => invoke<Issued>("prepare_apply_profile", { id: p.id }), { confirmLabel: "Apply" })}
            >
              {p.name}
            </DropdownMenu.Item>
          ))}
          {q.data && q.data.profiles.length === 0 && <div className="px-3 py-1.5 text-sm text-muted">No profiles</div>}
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  );
}

export function QuickActionsStrip() {
  const [busy, setBusy] = useState<QuickId | null>(null);
  return (
    <section aria-label="Quick actions" className="flex flex-wrap items-center gap-2">
      <span className="mr-1 text-xs font-medium text-muted">Quick actions</span>
      {ITEMS.map((it) => (
        <Button
          key={it.id}
          size="sm"
          title={it.hint}
          loading={busy === it.id}
          disabled={busy !== null && busy !== it.id}
          icon={<it.icon className="size-4" />}
          onClick={() => {
            setBusy(it.id);
            void runQuick(it.id).finally(() => setBusy(null));
          }}
        >
          {it.label}
        </Button>
      ))}
      <ProfileMenu />
    </section>
  );
}
