// Game overlay: a tiny click-through window that only listens to telemetry.
import { StrictMode, useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import { listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import type { Frame, Sections } from "@/lib/types";
import "../index.css";

function fmt(v: number | null | undefined, unit: string) {
  return v == null ? "N/A" : `${v.toFixed(0)}${unit}`;
}

function Overlay() {
  const [s, setS] = useState<Partial<Sections>>({});
  const [metrics, setMetrics] = useState<string[]>(["cpu", "gpu", "gpuTemp", "ram"]);
  useEffect(() => {
    invoke<{ sections: Partial<Sections> }>("get_latest")
      .then((l) => setS(l.sections))
      .catch((e) => invoke("log_frontend", { level: "warn", message: `overlay get_latest failed: ${JSON.stringify(e)}`, context: null }).catch(() => {}));
    invoke<{ overlay: { metrics: string[] } }>("get_settings").then((x) => setMetrics(x.overlay.metrics)).catch(() => {});
    const un = listen<Frame>("telemetry", (e) => setS((p) => ({ ...p, ...e.payload.sections })));
    return () => {
      void un.then((u) => u());
    };
  }, []);
  const rows: [string, string, string][] = [];
  if (metrics.includes("cpu")) rows.push(["cpu", "CPU", fmt(s.cpu?.total.value, "%")]);
  if (metrics.includes("gpu")) rows.push(["gpu", "GPU", fmt(s.gpu?.maxUtilization.value, "%")]);
  if (metrics.includes("gpuTemp")) rows.push(["gpuTemp", "GPU °C", fmt(s.gpu?.maxTemperature.value, "°")]);
  if (metrics.includes("ram")) rows.push(["ram", "RAM", fmt(s.memory?.usedPercent.value, "%")]);
  if (metrics.includes("fps")) rows.push(["fps", "FPS", "N/A"]);
  return (
    <div className="num m-1 inline-block rounded-xl px-3 py-2 text-[13px] text-white" style={{ background: "rgba(9,13,20,0.72)", textShadow: "0 1px 2px #000" }}>
      {rows.map(([k, label, v]) => (
        <div key={k} className="flex justify-between gap-4">
          <span style={{ color: "#8A98AD" }}>{label}</span>
          <span>{v}</span>
        </div>
      ))}
    </div>
  );
}

document.documentElement.style.background = "transparent";
document.body.style.background = "transparent";
createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <Overlay />
  </StrictMode>,
);
