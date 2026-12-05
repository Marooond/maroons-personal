import { act, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { ConfirmHost } from "./ConfirmHost";
import { useConfirm, cancelPending } from "@/lib/actions";

describe("ConfirmHost", () => {
  afterEach(() => act(() => useConfirm.setState({ pending: null, busy: false })));

  it("shows name, PID, path and children before ending a process", () => {
    const resolve = vi.fn();
    act(() =>
      useConfirm.setState({
        pending: {
          issued: {
            token: "t",
            expiresInSecs: 120,
            preview: {
              title: "End cmd.exe and its child processes?",
              target: { pid: 4242, name: "cmd.exe", exe: "C:\\Windows\\System32\\cmd.exe" },
              children: [{ pid: 4343, name: "ping.exe" }],
              warning: "Unsaved work in these programs will be lost.",
            },
          },
          confirmLabel: "End process tree",
          danger: true,
          resolve,
        },
      }),
    );
    render(<ConfirmHost />);
    const dlg = screen.getByRole("alertdialog");
    expect(dlg).toHaveTextContent("End cmd.exe and its child processes?");
    expect(dlg).toHaveTextContent("4242");
    expect(dlg).toHaveTextContent("C:\\Windows\\System32\\cmd.exe");
    expect(dlg).toHaveTextContent("ping.exe");
    expect(dlg).toHaveTextContent("Unsaved work");
    expect(screen.getByRole("button", { name: "End process tree" })).toBeInTheDocument();
  });

  it("cancelling resolves to null without executing", async () => {
    const resolve = vi.fn();
    act(() =>
      useConfirm.setState({
        pending: { issued: { token: "t", expiresInSecs: 120, preview: { title: "Apply Quiet?", diff: [{ what: "Power plan", from: "Balanced", to: "Power saver", change: false, available: false, note: "Not on this PC" }], changes: 1 } }, confirmLabel: "Apply", danger: false, resolve },
      }),
    );
    render(<ConfirmHost />);
    expect(screen.getByRole("alertdialog")).toHaveTextContent("not available");
    await userEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(resolve).toHaveBeenCalledWith(null);
    expect(useConfirm.getState().pending).toBeNull();
  });

  it("disables confirm when the diff has nothing to change", () => {
    act(() => useConfirm.setState({ pending: { issued: { token: "t", expiresInSecs: 1, preview: { title: "Apply?", diff: [], changes: 0 } }, confirmLabel: "Apply", danger: false, resolve: () => {} } }));
    render(<ConfirmHost />);
    expect(screen.getByRole("button", { name: "Nothing to change" })).toBeDisabled();
    act(() => cancelPending());
  });
});
