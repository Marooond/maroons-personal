import { useEffect } from "react";
import { inTauri, invoke } from "./ipc";

/** Keeps an on-demand backend collector running while the component is mounted. */
export function useCollectorDemand(id: "processes") {
  useEffect(() => {
    if (!inTauri) return;
    invoke("demand_collector", { id, on: true }).catch(() => {});
    return () => {
      invoke("demand_collector", { id, on: false }).catch(() => {});
    };
  }, [id]);
}
