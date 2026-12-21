import { mcpOp, ownServers, type McpAction, type McpServer } from "../../domain/agents/mcp";
import * as backend from "../../infrastructure/backend";
import { makeStore } from "../make-store";

// Settings › Plugins › the MCP servers an agent runs itself (Claude Code, Codex): the list, and the one action that runs
// at a time on a row, per agent.
type McpState = {
  servers: McpServer[] | null;
  /** The servers of plugins (`plugin:<plugin>:<server>`), shown on the plugin's row in Plugins */
  plugin: McpServer[];
  /** The row an action runs on (a sign-in waits for the browser, up to three minutes) */
  busy: { name: string; action: McpAction } | null;
  /** What went wrong on a row, or on the list when `name` is "" */
  error: { name: string; text: string } | null;
};

/** The agents that run MCP servers of their own (`caps.mcp`). */
export type McpProvider = "claude" | "codex";
const empty = (): McpState => ({ servers: null, plugin: [], busy: null, error: null });
export const useMcpStore = makeStore<Record<McpProvider, McpState>>(() => ({ claude: empty(), codex: empty() }));
const set = (provider: McpProvider, recipe: (draft: McpState) => void) =>
  useMcpStore.setState(draft => void recipe(draft[provider]));

const keep = (draft: McpState, all: McpServer[]) => {
  draft.servers = ownServers(all);
  draft.plugin = all.filter(server => !draft.servers!.includes(server));
};

/** The servers now; `quiet` keeps the old list shown meanwhile. */
export async function loadMcp(quiet = false, provider: McpProvider = "claude") {
  if (!quiet) set(provider, draft => void (draft.servers = null));
  try {
    const servers = await backend.agentMcp(provider, { op: "status" });
    set(provider, draft => keep(draft, servers));
  } catch (error) {
    set(provider, draft => void ((draft.servers = []), (draft.error = { name: "", text: String(error) })));
  }
}

/** One action on a row, then the list again (the answer of the action is that list). */
export async function runMcp(action: McpAction, server: string, provider: McpProvider = "claude") {
  if (useMcpStore.getState()[provider].busy) return;
  set(provider, draft => void ((draft.busy = { name: server, action }), (draft.error = null)));
  try {
    const servers = await backend.agentMcp(provider, mcpOp(action, server));
    set(provider, draft => keep(draft, servers));
  } catch (error) {
    set(provider, draft => void (draft.error = { name: server, text: String(error) }));
    await loadMcp(true, provider);
  } finally {
    set(provider, draft => void (draft.busy = null));
  }
}
