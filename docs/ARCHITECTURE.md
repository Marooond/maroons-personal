# Architecture

```
 React UI (WebView2)                         Rust backend (Tauri 2)
 ┌───────────────────────────┐   invoke()    ┌───────────────────────────────────────────────┐
 │ pages (features/*)        │ ────────────▶ │ commands/* ── validate inputs ──┐              │
 │ zustand telemetry store   │               │                                 ▼              │
 │ uPlot charts (no re-render)│ ◀── events ── │ telemetry thread ─ Scheduler ─ collectors/*    │
 │ ConfirmHost (tokens)      │  "telemetry"  │        │  ring buffer (10 min) + 5 s aggregator  │
 └───────────────────────────┘  "job-…"      │        ▼                                        │
                                             │   store (SQLite WAL): samples 5s/1m/1h, kv,    │
 Overlay window (click-through) ◀── events ──│   event_log, alerts, runs, game sessions       │
                                             │ actions/* ◀── confirm_action(token) only        │
                                             │ automation thread · games thread · jobs         │
                                             └───────────────────────────────────────────────┘
```

## Crates (`src-tauri/crates`)

| Crate | Responsibility |
|---|---|
| `core` | `Reading<T>` / `DataStatus` (the data truth model), `AppError`, units |
| `collectors` | One module per source behind the `Collector` trait; the `Scheduler` (tiers, back-off, isolation, background mode, on-demand collectors); inventory, drives, network detail, startup items, apps, games, file scanners, protected-process rules |
| `store` | SQLite with versioned migrations, kv settings, ring buffer, aggregation, rollups, retention, VACUUM, backup/restore, histories |
| `actions` | Every side effect: confirmation tokens, process end/priority (PID + creation time re-checked), power plans, path validation, Recycle Bin/permanent delete, cleanup categories, network diagnostics, allow-listed Windows hand-offs |
| `settings` | Typed settings with defaults and sanitisation |
| `alerts` | Thresholds with hysteresis, duration, de-duplication, snooze |
| `automation` | Rule model, cron, engine (rate limit, loop detection, kill switch), file organiser with undo |
| `reports` | Report model → CSV and a built-in PDF writer (vector charts) |
| `ai` | Redaction, prompts, provider request bodies, suggestion allow-list |

The app crate (`src-tauri/src`) wires these together: state, telemetry thread, commands, tray, overlay, jobs, games and automation threads.

## Data flow

1. **Sampling.** The telemetry thread runs `Scheduler::tick` (fast 1 s: CPU, memory, network; medium 2 s: GPU, disk, system; slow 30 s: power;
   on-demand: processes while a page needs them). Hidden window → background intervals; UI-only collectors pause.
2. **Fan-out.** Each frame's scalar metrics go to the ring buffer and the 5 s aggregator; sections go to `latest`; frame hooks run (tray tooltip,
   alerts); one `telemetry` event is emitted if the window is visible.
3. **History.** Every 5 s completed buckets are written in one transaction; every minute 5 s → 1 min rollup; every hour 1 min → 1 h, retention
   prune and conditional VACUUM.
4. **UI.** `lib/telemetry.ts` keeps the latest sections (zustand) and a 10-minute local ring; charts subscribe and redraw via uPlot without React renders.
5. **Actions.** `prepare_*` validates and returns a preview + single-use token → `ConfirmHost` shows it → `confirm_action(token)` executes in
   `commands/actions.rs`, re-validates targets and writes the event log. There is no other path to a side effect (automation file moves need a
   stored approval of the exact action; "end process" from automation only creates a pending confirmation; the AI cannot execute anything).

## Windows and permissions

The backend runs `asInvoker`. Tauri ACL: `build.rs` reads the command list from `src/lib.rs` and generates `permissions/main-window.toml`;
the main window gets that set, the overlay window only `get_latest`, `get_settings` and event listening. CSP forbids remote content.
