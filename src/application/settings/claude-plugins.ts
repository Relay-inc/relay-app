import type { PluginLists, PluginOp } from "../../domain/agents/plugins";
import * as backend from "../../infrastructure/backend";
import { makeStore } from "../make-store";

// Settings › Agents › Claude Code › Plugins: the lists, and the one action that runs at a time on a row. Every action
// answers with the lists after it, and the backend has the open conversations reload their plugins.
type PluginsState = {
  lists: PluginLists | null;
  /** The row an action runs on: a plugin's id, a marketplace's name, "add" or "marketplaces" (update all) */
  busy: string | null;
  /** What went wrong on a row (or "" for the list); `hint` when the terminal can do what the CLI refused */
  error: { row: string; text: string; hint: boolean } | null;
};
export const usePluginsStore = makeStore<PluginsState>(() => ({ lists: null, busy: null, error: null }));
const set = usePluginsStore.setState;

const PROVIDER = "claude";

/** The lists now; `quiet` keeps the old ones shown meanwhile. */
export async function loadPlugins(quiet = false) {
  if (!quiet) set(draft => void (draft.lists = null));
  try {
    const lists = await backend.agentPlugins(PROVIDER, { op: "list" });
    set(draft => void (draft.lists = lists));
  } catch (error) {
    set(
      draft =>
        void ((draft.lists = { installed: [], available: [], marketplaces: [] }),
        (draft.error = { row: "", text: String(error), hint: false })),
    );
  }
}

/** One action on a row; true when it worked (the caller clears its input). */
export async function runPlugin(row: string, op: PluginOp): Promise<boolean> {
  if (usePluginsStore.getState().busy) return false;
  set(draft => void ((draft.busy = row), (draft.error = null)));
  try {
    const lists = await backend.agentPlugins(PROVIDER, op);
    set(draft => void (draft.lists = lists));
    return true;
  } catch (error) {
    set(draft => void (draft.error = { row, text: String(error), hint: op.op === "install" || op.op === "update" }));
    return false;
  } finally {
    set(draft => void (draft.busy = null));
  }
}
