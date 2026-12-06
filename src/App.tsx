import { lazy, Suspense, useEffect, useState } from "react";
import { HashRouter, Navigate, Route, Routes, useLocation } from "react-router-dom";
import { Tooltip } from "radix-ui";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { Shell } from "@/components/Shell";
import { ErrorBoundary } from "@/components/ErrorBoundary";
import { Toaster } from "@/components/Toaster";
import { CommandPalette } from "@/components/CommandPalette";
import { ConfirmHost } from "@/components/ConfirmHost";
import { LoadingBlock } from "@/components/States";
import { useSettings } from "@/lib/settings";
import { startTelemetry } from "@/lib/telemetry";
import { NAV } from "@/nav";
import { ModulePending } from "@/features/ModulePending";

const OverviewPage = lazy(() => import("@/features/overview/OverviewPage"));
const HardwarePage = lazy(() => import("@/features/hardware/HardwarePage"));
const SettingsPage = lazy(() => import("@/features/settings/SettingsPage"));
const ProcessesPage = lazy(() => import("@/features/processes/ProcessesPage"));
const PerformancePage = lazy(() => import("@/features/performance/PerformancePage"));
const StoragePage = lazy(() => import("@/features/storage/StoragePage"));
const NetworkPage = lazy(() => import("@/features/network/NetworkPage"));
const AppsPage = lazy(() => import("@/features/apps/AppsPage"));
const GamesPage = lazy(() => import("@/features/games/GamesPage"));
const AutomationPage = lazy(() => import("@/features/automation/AutomationPage"));
const ReportsPage = lazy(() => import("@/features/reports/ReportsPage"));
const AiPage = lazy(() => import("@/features/ai/AiPage"));
const RightNowPage = lazy(() => import("@/features/toolkit/RightNowPage"));
const MemoryPage = lazy(() => import("@/features/toolkit/MemoryPage"));
const DualGpuPage = lazy(() => import("@/features/gpu/DualGpuPage"));
const PerformanceModesPage = lazy(() => import("@/features/perf/PerformanceModesPage"));

const queryClient = new QueryClient({
  defaultOptions: { queries: { retry: 1, refetchOnWindowFocus: false, staleTime: 30_000 } },
});

const PENDING_SUMMARY: Record<string, string> = {
};

function PageFrame({ children }: { children: React.ReactNode }) {
  const loc = useLocation();
  return (
    <ErrorBoundary scope="page" resetKey={loc.pathname}>
      <Suspense
        fallback={
          <div className="p-6">
            <LoadingBlock rows={6} label="Loading page" />
          </div>
        }
      >
        {children}
      </Suspense>
    </ErrorBoundary>
  );
}

function StartRoute() {
  const s = useSettings((x) => x.settings);
  if (s.restoreLastPage && s.lastPage && s.lastPage !== "/" && NAV.some((n) => n.path === s.lastPage)) {
    return <Navigate to={s.lastPage} replace />;
  }
  return <Navigate to="/overview" replace />;
}

export default function App() {
  const load = useSettings((s) => s.load);
  const loaded = useSettings((s) => s.loaded);
  const [booted] = useState(() => Date.now());
  useEffect(() => {
    load();
    startTelemetry();
  }, [load]);
  void booted;

  if (!loaded) return <div className="h-full bg-bg" aria-busy="true" />;

  return (
    <ErrorBoundary scope="app">
      <QueryClientProvider client={queryClient}>
        <Tooltip.Provider>
          <HashRouter>
            <Shell>
              <Routes>
                <Route path="/" element={<StartRoute />} />
                <Route path="/overview" element={<PageFrame><OverviewPage /></PageFrame>} />
                <Route path="/hardware" element={<PageFrame><HardwarePage /></PageFrame>} />
                <Route path="/settings" element={<PageFrame><SettingsPage /></PageFrame>} />
                <Route path="/processes" element={<PageFrame><ProcessesPage /></PageFrame>} />
                <Route path="/performance" element={<PageFrame><PerformancePage /></PageFrame>} />
                <Route path="/storage" element={<PageFrame><StoragePage /></PageFrame>} />
                <Route path="/network" element={<PageFrame><NetworkPage /></PageFrame>} />
                <Route path="/apps" element={<PageFrame><AppsPage /></PageFrame>} />
                <Route path="/games" element={<PageFrame><GamesPage /></PageFrame>} />
                <Route path="/automation" element={<PageFrame><AutomationPage /></PageFrame>} />
                <Route path="/reports" element={<PageFrame><ReportsPage /></PageFrame>} />
                <Route path="/ai" element={<PageFrame><AiPage /></PageFrame>} />
                <Route path="/right-now" element={<PageFrame><RightNowPage /></PageFrame>} />
                <Route path="/memory" element={<PageFrame><MemoryPage /></PageFrame>} />
                <Route path="/gpus" element={<PageFrame><DualGpuPage /></PageFrame>} />
                <Route path="/modes" element={<PageFrame><PerformanceModesPage /></PageFrame>} />
                {NAV.filter((n) => PENDING_SUMMARY[n.path]).map((n) => (
                  <Route key={n.path} path={n.path} element={<PageFrame><ModulePending item={n} summary={PENDING_SUMMARY[n.path]!} /></PageFrame>} />
                ))}
                <Route path="*" element={<Navigate to="/overview" replace />} />
              </Routes>
            </Shell>
            <CommandPalette />
            <ConfirmHost />
          </HashRouter>
          <Toaster />
        </Tooltip.Provider>
      </QueryClientProvider>
    </ErrorBoundary>
  );
}
