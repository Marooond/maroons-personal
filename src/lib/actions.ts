// The UI half of the destructive-action contract: a prepare_* command returns a
// preview and a single-use token; the ConfirmHost dialog shows the preview and
// only an explicit click redeems the token with confirm_action.
import { create } from "zustand";
import { errorMessage, invoke } from "./ipc";
import { toast } from "./toast";

export interface Issued {
  token: string;
  expiresInSecs: number;
  preview: Preview;
}

export interface DiffItem {
  what: string;
  from: string;
  to: string;
  change: boolean;
  available: boolean;
  note?: string | null;
}

export interface Preview {
  title: string;
  target?: { pid?: number; name?: string; exe?: string | null; createTime?: string };
  children?: { pid: number; name: string }[];
  warning?: string;
  note?: string;
  from?: string;
  to?: string;
  diff?: DiffItem[];
  changes?: number;
  [k: string]: unknown;
}

export interface ActionResult {
  ok: boolean;
  summary: string;
  details: unknown;
  logId: number | null;
}

interface Pending {
  issued: Issued;
  confirmLabel: string;
  danger: boolean;
  resolve: (r: ActionResult | null) => void;
}

interface ConfirmState {
  pending: Pending | null;
  busy: boolean;
  set: (p: Partial<ConfirmState>) => void;
}

export const useConfirm = create<ConfirmState>((set) => ({ pending: null, busy: false, set: (p) => set(p) }));

/**
 * Prepares an action, asks the user, and executes only if they confirm.
 * Resolves to the result, or null if cancelled or refused.
 */
export async function runAction(prepare: () => Promise<Issued>, opts: { confirmLabel: string; danger?: boolean; successToast?: boolean }): Promise<ActionResult | null> {
  let issued: Issued;
  try {
    issued = await prepare();
  } catch (e) {
    toast.error("Can't do that", errorMessage(e));
    return null;
  }
  const result = await new Promise<ActionResult | null>((resolve) => {
    useConfirm.getState().set({ pending: { issued, confirmLabel: opts.confirmLabel, danger: opts.danger ?? false, resolve } });
  });
  if (result && opts.successToast !== false) toast.success(result.summary);
  return result;
}

export async function confirmPending(): Promise<void> {
  const { pending, set } = useConfirm.getState();
  if (!pending) return;
  set({ busy: true });
  try {
    const r = await invoke<ActionResult>("confirm_action", { token: pending.issued.token });
    set({ pending: null, busy: false });
    pending.resolve(r);
  } catch (e) {
    set({ pending: null, busy: false });
    toast.error("Action failed", errorMessage(e));
    pending.resolve(null);
  }
}

export function cancelPending() {
  const { pending, set } = useConfirm.getState();
  if (!pending) return;
  invoke("cancel_action", { token: pending.issued.token }).catch(() => {});
  set({ pending: null, busy: false });
  pending.resolve(null);
}
