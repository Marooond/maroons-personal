import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { ErrorBoundary } from "./ErrorBoundary";
import { EmptyState, ErrorState, LoadingBlock } from "./States";
import { Toggle } from "./ui";
import { useState } from "react";

function Boom(): never {
  throw new Error("kaboom");
}

describe("ErrorBoundary", () => {
  it("shows a crash screen with restart and log folder actions", () => {
    const spy = vi.spyOn(console, "error").mockImplementation(() => {});
    render(
      <ErrorBoundary scope="app">
        <Boom />
      </ErrorBoundary>,
    );
    expect(screen.getByRole("alert")).toHaveTextContent("kaboom");
    expect(screen.getByRole("button", { name: "Restart" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Open log folder" })).toBeInTheDocument();
    spy.mockRestore();
  });
});

describe("states", () => {
  it("loading, empty and error states are announced", () => {
    const retry = vi.fn();
    render(
      <>
        <LoadingBlock label="Loading drives" />
        <EmptyState title="No duplicates found" body="Try another folder" />
        <ErrorState message="Access denied" onRetry={retry} />
      </>,
    );
    expect(screen.getByRole("status", { name: "Loading drives" })).toBeInTheDocument();
    expect(screen.getByText("No duplicates found")).toBeInTheDocument();
    expect(screen.getByRole("alert")).toHaveTextContent("Access denied");
    screen.getByRole("button", { name: /Retry/ }).click();
    expect(retry).toHaveBeenCalled();
  });
});

describe("keyboard", () => {
  it("toggles are operable with the keyboard", async () => {
    function T() {
      const [on, setOn] = useState(false);
      return <Toggle label="Launch at login" checked={on} onChange={setOn} />;
    }
    render(<T />);
    const sw = screen.getByRole("switch", { name: "Launch at login" });
    sw.focus();
    await userEvent.keyboard(" ");
    expect(sw).toHaveAttribute("aria-checked", "true");
  });
});
