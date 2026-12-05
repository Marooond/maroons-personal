import { render, screen } from "@testing-library/react";
import { Tooltip } from "radix-ui";
import { StatusChip, ReadingValue } from "./Provenance";
import type { DataStatus, Reading } from "@/lib/reading";

const ALL: DataStatus[] = ["live", "cached", "unavailable", "unsupported", "permission_required", "error", "simulated"];
const LABEL: Record<DataStatus, RegExp> = {
  live: /^LIVE$/,
  cached: /^CACHED/,
  unavailable: /^N\/A$/,
  unsupported: /^N\/A$/,
  permission_required: /^ADMIN$/,
  error: /^ERROR$/,
  simulated: /^DEMO$/,
};

function r(status: DataStatus, value: number | null = 1): Reading<number> {
  return { value, status, source: "PDH:\\Test", sampledAt: Date.now() - 5000, note: status === "live" ? undefined : `reason for ${status}` };
}

const wrap = (ui: React.ReactNode) => render(<Tooltip.Provider>{ui}</Tooltip.Provider>);

describe("StatusChip", () => {
  it.each(ALL)("renders a text label, status data attribute and accessible source for %s", (status) => {
    wrap(<StatusChip reading={r(status)} />);
    const chip = screen.getByRole("status");
    expect(chip).toHaveAttribute("data-status", status);
    expect(chip.textContent).toMatch(LABEL[status]);
    // Never colour-only: there is visible text and an icon.
    expect(chip.querySelector("svg")).not.toBeNull();
    expect(chip.getAttribute("aria-label")).toContain("PDH:\\Test");
    if (status !== "live") expect(chip.getAttribute("aria-label")).toContain(`reason for ${status}`);
  });

  it("shows the age of cached readings", () => {
    wrap(<StatusChip reading={r("cached")} now={Date.now()} />);
    expect(screen.getByRole("status").textContent).toMatch(/CACHED 5s ago/);
  });
});

describe("ReadingValue", () => {
  it("formats live values", () => {
    wrap(<ReadingValue reading={r("live", 42.4)} format={(v) => `${v.toFixed(0)}%`} />);
    expect(screen.getByText("42%")).toBeInTheDocument();
  });

  it("shows N/A with the reason instead of zero or blank", () => {
    wrap(<ReadingValue reading={{ value: null, status: "unsupported", source: "none", sampledAt: 0, note: "Requires optional sensor driver" }} format={(v: number) => `${v} °C`} />);
    const el = screen.getByText("N/A");
    expect(el.getAttribute("aria-label")).toContain("Requires optional sensor driver");
    expect(screen.queryByText(/0 °C/)).toBeNull();
  });

  it("shows a loading ellipsis before the first sample", () => {
    wrap(<ReadingValue reading={undefined} format={String} />);
    expect(screen.getByText("…")).toBeInTheDocument();
  });
});
