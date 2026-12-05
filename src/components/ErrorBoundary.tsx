import { Component, type ErrorInfo, type ReactNode } from "react";
import { AlertOctagon } from "lucide-react";
import { logToBackend } from "@/lib/logger";
import { invoke } from "@/lib/ipc";

interface Props {
  children: ReactNode;
  /** Page-level boundaries show a smaller message and keep the shell alive. */
  scope?: "app" | "page";
  resetKey?: string;
}

interface State {
  error: Error | null;
}

export class ErrorBoundary extends Component<Props, State> {
  state: State = { error: null };

  static getDerivedStateFromError(error: Error): State {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    logToBackend("error", `React error boundary (${this.props.scope ?? "app"}): ${error.message}`, `${error.stack}\n${info.componentStack}`);
  }

  componentDidUpdate(prev: Props) {
    if (prev.resetKey !== this.props.resetKey && this.state.error) this.setState({ error: null });
  }

  render() {
    const { error } = this.state;
    if (!error) return this.props.children;
    const page = this.props.scope === "page";
    return (
      <div role="alert" className={page ? "p-8" : "flex h-full items-center justify-center p-8"}>
        <div className="mx-auto max-w-xl rounded-2xl border border-crit/40 bg-panel p-6">
          <div className="mb-3 flex items-center gap-3">
            <AlertOctagon className="size-6 text-crit" aria-hidden />
            <h1 className="text-lg font-semibold">{page ? "This page hit an error" : "Maroon's Personal hit an error"}</h1>
          </div>
          <p className="mb-2 text-sm text-muted">The error was written to the log on this PC. Nothing was uploaded.</p>
          <pre className="selectable mb-4 max-h-40 overflow-auto rounded-lg bg-hover p-3 text-xs">{error.message}</pre>
          <div className="flex gap-2">
            {page ? (
              <button className="rounded-[10px] bg-accent-fill px-4 py-2 text-sm font-medium text-on-accent" onClick={() => this.setState({ error: null })}>
                Try again
              </button>
            ) : (
              <button className="rounded-[10px] bg-accent-fill px-4 py-2 text-sm font-medium text-on-accent" onClick={() => window.location.reload()}>
                Restart
              </button>
            )}
            <button className="rounded-[10px] border border-border px-4 py-2 text-sm" onClick={() => invoke("open_log_folder").catch(() => {})}>
              Open log folder
            </button>
          </div>
        </div>
      </div>
    );
  }
}
