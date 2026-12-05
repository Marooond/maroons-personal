import { useEffect, useMemo, useState } from "react";
import { useNavigate, useSearchParams } from "react-router-dom";
import { useQuery } from "@tanstack/react-query";
import { AppWindow, ExternalLink, FolderOpen, Link2, Trash2 } from "lucide-react";
import { Page, PageHeader } from "@/components/PageHeader";
import { Button, Input, Panel, Select, Tip, cx } from "@/components/ui";
import { EmptyState, ErrorState, LoadingBlock } from "@/components/States";
import { errorMessage, invoke, inTauri } from "@/lib/ipc";
import { runAction, type Issued } from "@/lib/actions";
import { usePalette } from "@/lib/palette";
import { toast } from "@/lib/toast";
import * as f from "@/lib/format";

interface App {
  id: string;
  name: string;
  version: string | null;
  publisher: string | null;
  installDate: string | null;
  installLocation: string | null;
  sizeBytes: number | null;
  source: string;
  iconExe: string | null;
  canUninstall: boolean;
  uninstallKind: string;
  appUserModelId: string | null;
  runsAtStartup: boolean;
}

type SortKey = "name" | "publisher" | "installDate" | "sizeBytes";

export default function AppsPage() {
  const q = useQuery({ queryKey: ["apps"], queryFn: () => invoke<{ apps: App[]; storeError: string | null }>("get_apps"), enabled: inTauri, staleTime: 60_000 });
  const [params, setParams] = useSearchParams();
  const navigate = useNavigate();
  const [search, setSearch] = useState(params.get("q") ?? "");
  const [source, setSource] = useState<"all" | "registry" | "store">("all");
  const [sort, setSort] = useState<{ key: SortKey; desc: boolean }>({ key: "name", desc: false });
  const register = usePalette((s) => s.register);
  const unregister = usePalette((s) => s.unregister);

  useEffect(() => {
    register("apps", (q.data?.apps ?? []).map((a) => ({ id: `app:${a.id}`, title: a.name, group: "App", icon: AppWindow, keywords: a.publisher ?? "", run: () => navigate(`/apps?q=${encodeURIComponent(a.name)}`) })));
    return () => unregister("apps");
  }, [q.data, register, unregister, navigate]);
  useEffect(() => {
    const p = params.get("q");
    if (p !== null) setSearch(p);
  }, [params]);

  const rows = useMemo(() => {
    const list = (q.data?.apps ?? []).filter(
      (a) =>
        (source === "all" || (source === "store" ? a.source.includes("Store") : !a.source.includes("Store"))) &&
        (!search || `${a.name} ${a.publisher ?? ""}`.toLowerCase().includes(search.toLowerCase())),
    );
    const v = (a: App) => (sort.key === "sizeBytes" ? a.sizeBytes ?? -1 : (a[sort.key] ?? "").toString().toLowerCase());
    return list.sort((a, b) => {
      const x = v(a);
      const y = v(b);
      const c = x < y ? -1 : x > y ? 1 : 0;
      return sort.desc ? -c : c;
    });
  }, [q.data, search, source, sort]);

  const uninstall = (a: App) => runAction(() => invoke<Issued>("prepare_uninstall", { id: a.id }), { confirmLabel: a.id.startsWith("msix:") ? "Open Settings" : "Start uninstaller" });
  const shortcut = (a: App) =>
    invoke<string>("create_desktop_shortcut", { id: a.id })
      .then((p) => toast.success("Shortcut created", p))
      .catch((e) => toast.error("No shortcut created", errorMessage(e)));

  const th = (key: SortKey, label: string, right?: boolean) => (
    <th className={cx("font-normal", right && "text-right")} aria-sort={sort.key === key ? (sort.desc ? "descending" : "ascending") : "none"}>
      <button className="hover:text-text" onClick={() => setSort((s) => ({ key, desc: s.key === key ? !s.desc : key === "sizeBytes" || key === "installDate" }))}>
        {label}
        {sort.key === key ? (sort.desc ? " ↓" : " ↑") : ""}
      </button>
    </th>
  );

  return (
    <Page>
      <PageHeader
        title="Applications"
        description="Installed apps from the registry and the Microsoft Store. Uninstalling always hands off to the app's own uninstaller or Windows Settings; nothing is removed silently."
        actions={
          <Button variant="ghost" onClick={() => invoke("open_settings_page", { page: "ms-settings:appsfeatures" })} icon={<ExternalLink className="size-3.5" />}>
            Installed apps in Settings
          </Button>
        }
      />
      {q.isLoading ? (
        <LoadingBlock rows={10} label="Reading installed apps" />
      ) : q.error ? (
        <ErrorState message={errorMessage(q.error)} onRetry={() => q.refetch()} />
      ) : (
        <Panel>
          <div className="mb-3 flex flex-wrap items-end gap-2">
            <Input
              data-page-search
              placeholder="Search name or publisher (Ctrl+F)"
              value={search}
              onChange={(e) => {
                setSearch(e.target.value);
                setParams({}, { replace: true });
              }}
              className="w-80"
            />
            <Select label="" value={source} onChange={setSource} options={[{ value: "all", label: "All sources" }, { value: "registry", label: "Desktop apps (registry)" }, { value: "store", label: "Microsoft Store / MSIX" }]} className="w-56" />
            <div className="flex-1" />
            <span className="text-xs text-muted">
              {rows.length} of {q.data?.apps.length} apps
            </span>
          </div>
          {q.data?.storeError && <p className="mb-2 text-xs text-warn">Store apps could not be listed: {q.data.storeError}</p>}
          {rows.length === 0 ? (
            <EmptyState title="No apps match" />
          ) : (
            <table className="w-full text-sm">
              <thead className="text-left text-xs text-muted">
                <tr>
                  {th("name", "Name")}
                  {th("publisher", "Publisher")}
                  {th("installDate", "Installed")}
                  {th("sizeBytes", "Size", true)}
                  <th className="pl-3 font-normal">Source</th>
                  <th className="font-normal" />
                </tr>
              </thead>
              <tbody>
                {rows.map((a) => (
                  <tr key={a.id} className="border-t border-border/60 align-middle">
                    <td className="py-1.5 pr-2">
                      <div className="font-medium">{a.name}</div>
                      <div className="text-xs text-muted">
                        {a.version ?? ""}
                        {a.runsAtStartup && <span className="ml-2 rounded-full bg-warn/15 px-1.5 text-[10px] text-warn">runs at startup</span>}
                      </div>
                    </td>
                    <td className="pr-2 text-xs text-muted">{a.publisher ?? "—"}</td>
                    <td className="num whitespace-nowrap pr-2 text-xs">{a.installDate ?? "—"}</td>
                    <td className="num whitespace-nowrap text-right text-xs">{a.sizeBytes ? f.bytes(a.sizeBytes) : <span className="text-muted">—</span>}</td>
                    <td className="pl-3 text-xs text-muted">{a.source}</td>
                    <td className="whitespace-nowrap pl-2 text-right">
                      <Tip label={a.installLocation ? "Open install folder" : "No install folder reported"}>
                        <span>
                          <Button size="sm" variant="ghost" aria-label={`Open install folder of ${a.name}`} disabled={!a.installLocation} onClick={() => invoke("open_app_folder", { id: a.id }).catch((e) => toast.error("Can't open", errorMessage(e)))} icon={<FolderOpen className="size-3.5" />} />
                        </span>
                      </Tip>
                      <Tip label={a.iconExe || a.appUserModelId ? "Create desktop shortcut" : "This app does not say which program to start"}>
                        <span>
                          <Button size="sm" variant="ghost" aria-label={`Create desktop shortcut for ${a.name}`} disabled={!a.iconExe && !a.appUserModelId} onClick={() => shortcut(a)} icon={<Link2 className="size-3.5" />} />
                        </span>
                      </Tip>
                      <Tip label={a.canUninstall ? `Uninstall (${a.uninstallKind})` : "Windows marks this as not removable"}>
                        <span>
                          <Button size="sm" variant="ghost" aria-label={`Uninstall ${a.name}`} disabled={!a.canUninstall} onClick={() => uninstall(a)} icon={<Trash2 className="size-3.5" />} />
                        </span>
                      </Tip>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </Panel>
      )}
    </Page>
  );
}
