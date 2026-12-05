import { Construction } from "lucide-react";
import { Page, PageHeader } from "@/components/PageHeader";
import { EmptyState } from "@/components/States";
import type { NavItem } from "@/nav";

/** Honest placeholder for a module whose milestone is not built yet. No fake controls. */
export function ModulePending({ item, summary }: { item: NavItem; summary: string }) {
  return (
    <Page>
      <PageHeader title={item.label} description={summary} />
      <div className="rounded-[14px] border border-dashed border-border bg-panel">
        <EmptyState
          icon={<Construction className="size-8" />}
          title={`${item.label} arrives in milestone ${item.milestone}`}
          body="This page is routed and reserved, but its features are not built yet. Nothing here pretends to work. Progress is tracked in PROGRESS.md."
        />
      </div>
    </Page>
  );
}
