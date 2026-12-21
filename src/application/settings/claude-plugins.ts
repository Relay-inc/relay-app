import type { PluginLists, PluginOp } from "../../domain/agents/plugins";
import * as backend from "../../infrastructure/backend";
import { makeStore } from "../make-store";

// Settings › Agents › <agent> › Plugins: the lists, and the one action that runs at a time on a row. Every action
// answers with the lists after it, and the backend has the open conversations reload their plugins.
type PluginsState = {
  /** The agent the lists are of; an answer for another one (the page moved on) is dropped */
  provider: string;
  lists: PluginLists | null;
  /** The row an action runs on: a plugin's id, a marketplace's name, "add" or "marketplaces" (update all) */
  busy: string | null;
  /** What went wrong on a row (or "" for the list); `hint` when the terminal can do what the CLI refused */
  error: { row: string; text: string; hint: boolean } | null;
};
export const usePluginsStore = makeStore<PluginsState>(() => ({ provider: "", lists: null, busy: null, error: null }));
const current = (provider: string) => usePluginsStore.getState().provider === provider;
const set = usePluginsStore.setState;

/** `provider`'s lists now; `quiet` keeps the old ones shown meanwhile. */
export async function loadPlugins(provider: string, quiet = false) {
  if (!quiet || !current(provider))
    set(draft => void ((draft.provider = provider), (draft.lists = null), (draft.error = null)));
  try {
    const lists = await backend.agentPlugins(provider, { op: "list" });
    if (current(provider)) set(draft => void (draft.lists = lists));
  } catch (error) {
    if (current(provider))
      set(
        draft =>
          void ((draft.lists = { installed: [], available: [], marketplaces: [] }),
          (draft.error = { row: "", text: String(error), hint: false })),
      );
  }
}

/** One action on a row; true when it worked (the caller clears its input). */
export async function runPlugin(provider: string, row: string, op: PluginOp): Promise<boolean> {
  if (usePluginsStore.getState().busy) return false;
  set(draft => void ((draft.busy = row), (draft.error = null)));
  try {
    const lists = await backend.agentPlugins(provider, op);
    if (current(provider)) set(draft => void (draft.lists = lists));
    return true;
  } catch (error) {
    set(draft => void (draft.error = { row, text: String(error), hint: op.op === "install" || op.op === "update" }));
    return false;
  } finally {
    set(draft => void (draft.busy = null));
  }
}
