import { useEffect, useMemo, useRef, useState, type ComponentType } from "react";
import ReactGridLayout, { useContainerWidth } from "react-grid-layout";
import "react-grid-layout/css/styles.css";
import "react-resizable/css/styles.css";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Check, LayoutGrid, Plus, RotateCcw, Save, Trash2, X } from "lucide-react";
import { Page, PageHeader } from "@/components/PageHeader";
import { Button, Input, Select } from "@/components/ui";
import { invoke, errorMessage, inTauri } from "@/lib/ipc";
import { toast } from "@/lib/toast";
import { useSettings } from "@/lib/settings";
import { useTelemetry } from "@/lib/telemetry";
import { QuickActionsStrip } from "@/features/toolkit/QuickActions";
import { BatteryTile, CpuTile, DiskTile, GpuTile, HealthTile, MemoryTile, NetworkTile, StorageTile, SystemTile, TempsTile } from "./widgets";

interface Item {
  i: string;
  x: number;
  y: number;
  w: number;
  h: number;
  minW?: number;
  minH?: number;
}

const WIDGETS: Record<string, { title: string; C: ComponentType; minW: number; minH: number }> = {
  health: { title: "Health summary", C: HealthTile, minW: 3, minH: 3 },
  cpu: { title: "CPU", C: CpuTile, minW: 2, minH: 2 },
  gpu: { title: "GPU", C: GpuTile, minW: 2, minH: 2 },
  memory: { title: "Memory", C: MemoryTile, minW: 2, minH: 2 },
  network: { title: "Network", C: NetworkTile, minW: 2, minH: 2 },
  disk: { title: "Disk activity", C: DiskTile, minW: 2, minH: 2 },
  temps: { title: "Temperatures", C: TempsTile, minW: 2, minH: 2 },
  storage: { title: "Storage", C: StorageTile, minW: 2, minH: 2 },
  system: { title: "System", C: SystemTile, minW: 2, minH: 2 },
  battery: { title: "Battery", C: BatteryTile, minW: 2, minH: 2 },
};

export const DEFAULT_LAYOUT: Item[] = [
  { i: "health", x: 0, y: 0, w: 4, h: 5 },
  { i: "cpu", x: 4, y: 0, w: 4, h: 2 },
  { i: "gpu", x: 8, y: 0, w: 4, h: 2 },
  { i: "memory", x: 4, y: 2, w: 4, h: 2 },
  { i: "network", x: 8, y: 2, w: 4, h: 2 },
  { i: "disk", x: 4, y: 4, w: 4, h: 2 },
  { i: "temps", x: 8, y: 4, w: 4, h: 3 },
  { i: "storage", x: 0, y: 5, w: 4, h: 2 },
  { i: "system", x: 4, y: 6, w: 4, h: 2 },
  { i: "battery", x: 8, y: 7, w: 4, h: 2 },
];

function withMins(items: Item[]): Item[] {
  return items.filter((it) => WIDGETS[it.i]).map((it) => ({ ...it, minW: WIDGETS[it.i]!.minW, minH: WIDGETS[it.i]!.minH }));
}

export default function OverviewPage() {
  const layoutName = useSettings((s) => s.settings.overviewLayout);
  const update = useSettings((s) => s.update);
  const hasBattery = useTelemetry((s) => s.sections.power?.hasBattery);
  const qc = useQueryClient();
  const [editing, setEditing] = useState(false);
  const [items, setItems] = useState<Item[] | null>(null);
  const [newName, setNewName] = useState("");
  const saveTimer = useRef<number | undefined>(undefined);
  const { width, containerRef, mounted } = useContainerWidth();

  const layouts = useQuery({ queryKey: ["layouts"], queryFn: () => invoke<string[]>("list_layouts"), enabled: inTauri });

  useEffect(() => {
    let cancelled = false;
    (async () => {
      let stored: { items?: Item[] } | null = null;
      if (inTauri) {
        try {
          stored = await invoke<{ items?: Item[] } | null>("get_layout", { name: layoutName });
        } catch {
          stored = null;
        }
      }
      if (!cancelled) setItems(withMins(stored?.items?.length ? stored.items : DEFAULT_LAYOUT));
    })();
    return () => {
      cancelled = true;
    };
  }, [layoutName]);

  // Desktops have no battery: the tile is hidden, not shown empty.
  const visible = useMemo(() => (items ?? []).filter((it) => !(it.i === "battery" && hasBattery === false)), [items, hasBattery]);
  const hidden = Object.keys(WIDGETS).filter((k) => !(items ?? []).some((it) => it.i === k) && !(k === "battery" && hasBattery === false));

  const persist = (next: Item[], name = layoutName) => {
    window.clearTimeout(saveTimer.current);
    saveTimer.current = window.setTimeout(() => {
      invoke("save_layout", { name, layout: { items: next.map(({ i, x, y, w, h }) => ({ i, x, y, w, h })) } })
        .then(() => qc.invalidateQueries({ queryKey: ["layouts"] }))
        .catch((e) => toast.error("Layout not saved", errorMessage(e)));
    }, 400);
  };

  const onLayoutChange = (l: readonly Item[]) => {
    if (!editing || !items) return;
    const next = items.map((it) => {
      const m = l.find((x) => x.i === it.i);
      return m ? { ...it, x: m.x, y: m.y, w: m.w, h: m.h } : it;
    });
    setItems(next);
    persist(next);
  };

  const add = (id: string) => {
    if (!items) return;
    const y = Math.max(0, ...items.map((it) => it.y + it.h));
    const next = withMins([...items, { i: id, x: 0, y, w: 4, h: WIDGETS[id]!.minH }]);
    setItems(next);
    persist(next);
  };
  const remove = (id: string) => {
    if (!items) return;
    const next = items.filter((it) => it.i !== id);
    setItems(next);
    persist(next);
  };
  const reset = () => {
    const next = withMins(DEFAULT_LAYOUT);
    setItems(next);
    persist(next);
    toast.success("Layout reset to default");
  };
  const saveAs = async () => {
    const name = newName.trim();
    if (!/^[\w -]{1,40}$/.test(name)) {
      toast.error("Invalid name", "Use letters, numbers, spaces, - and _ (max 40).");
      return;
    }
    try {
      await invoke("save_layout", { name, layout: { items } });
      await update({ overviewLayout: name });
      setNewName("");
      qc.invalidateQueries({ queryKey: ["layouts"] });
      toast.success(`Saved layout “${name}”`);
    } catch (e) {
      toast.error("Layout not saved", errorMessage(e));
    }
  };
  const del = async () => {
    if (layoutName === "default") return;
    try {
      await invoke("delete_layout", { name: layoutName });
      await update({ overviewLayout: "default" });
      qc.invalidateQueries({ queryKey: ["layouts"] });
      toast.success("Layout deleted");
    } catch (e) {
      toast.error("Could not delete layout", errorMessage(e));
    }
  };

  const names = [...new Set(["default", ...(layouts.data ?? [])])];

  return (
    <Page wide>
      <PageHeader
        title="Overview"
        description="Is my PC healthy right now? Every tile shows where its number comes from."
        actions={
          <>
            <Select label="Layout" value={layoutName} onChange={(v) => update({ overviewLayout: v })} options={names.map((n) => ({ value: n, label: n === "default" ? "Default" : n }))} className="w-44" />
            <Button variant={editing ? "primary" : "secondary"} onClick={() => setEditing((e) => !e)} icon={editing ? <Check className="size-4" /> : <LayoutGrid className="size-4" />} className="self-end">
              {editing ? "Done" : "Customise"}
            </Button>
          </>
        }
      />
      {!editing && (
        <div className="mb-4">
          <QuickActionsStrip />
        </div>
      )}
      {editing && (
        <div className="mb-4 flex flex-wrap items-end gap-3 rounded-[14px] border border-border bg-panel p-3">
          <div className="text-xs text-muted">Drag tiles by their title, resize from the corner.</div>
          <div className="flex-1" />
          {hidden.length > 0 && (
            <Select label="Add widget" value={"" as string} onChange={(v) => v && add(v)} options={[{ value: "", label: "Choose…" }, ...hidden.map((k) => ({ value: k, label: WIDGETS[k]!.title }))]} className="w-44" />
          )}
          <Input label="Save as new layout" value={newName} onChange={(e) => setNewName(e.target.value)} placeholder="e.g. Gaming" className="w-40" />
          <Button onClick={saveAs} icon={<Save className="size-4" />} disabled={!newName.trim()}>
            Save as
          </Button>
          <Button onClick={reset} icon={<RotateCcw className="size-4" />}>
            Reset to default
          </Button>
          {layoutName !== "default" && (
            <Button variant="danger" onClick={del} icon={<Trash2 className="size-4" />}>
              Delete “{layoutName}”
            </Button>
          )}
        </div>
      )}
      <div ref={containerRef as React.RefObject<HTMLDivElement>}>
        {mounted && items && (
          <ReactGridLayout
            width={width}
            layout={visible}
            gridConfig={{ cols: 12, rowHeight: 76, margin: [12, 12] }}
            dragConfig={{ enabled: editing, handle: ".drag-handle" }}
            resizeConfig={{ enabled: editing }}
            onLayoutChange={(l) => onLayoutChange(l as readonly Item[])}
          >
            {visible.map((it) => {
              const W = WIDGETS[it.i]!;
              return (
                <div key={it.i} className={editing ? "rounded-[14px] ring-1 ring-accent/40" : undefined}>
                  {editing && (
                    <button aria-label={`Remove ${W.title}`} onClick={() => remove(it.i)} className="absolute -right-2 -top-2 z-10 grid size-6 place-items-center rounded-full border border-border bg-panel-2 text-muted hover:text-crit">
                      <X className="size-3.5" />
                    </button>
                  )}
                  <W.C />
                </div>
              );
            })}
          </ReactGridLayout>
        )}
      </div>
      {editing && hidden.length === 0 && (
        <p className="mt-3 flex items-center gap-1 text-xs text-muted">
          <Plus className="size-3" /> All widgets are on the board.
        </p>
      )}
    </Page>
  );
}
