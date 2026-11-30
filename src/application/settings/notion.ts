import { refsOf, workspacesOf, type NotionRef, type NotionWorkspace } from "../../domain/notion/rules";
import type { Message, Settings } from "../../domain/settings/types";
import * as backend from "../../infrastructure/backend";
import { t } from "../../shared/i18n";
import { useSettingsStore } from "./store";
import { commit, save } from "./window";

// Settings for Notion: one internal integration per Notion workspace, each with its own token, on Notion's page in
// Integrations. A token goes to the keychain (vault-app.notion, account ws.<id>, src-tauri/src/notion.rs) and never comes
// back; settings.json lists the workspaces as `integrations.notion.workspaces`. Each integration sees only the pages shared
// with it. The page or database a vault project is linked to is in Settings › Projects (`notion.<vault project>`).

const current = () => useSettingsStore.getState().settings;
/** The connected workspaces, in the order they were added. */
export const notionWorkspaces = (settings: Settings = current()) => workspacesOf(settings.integrations.notion);
const withWorkspaces = (settings: Settings, workspaces: NotionWorkspace[]): Settings => ({
  ...settings,
  // a list in an integration's config: the Rust side reads it, IntegrationConfig only types scalars
  integrations: { ...settings.integrations, notion: { on: workspaces.length > 0, workspaces } as never },
});
const tokensChanged = (has: boolean) =>
  useSettingsStore.setState(draft => {
    draft.integrations.tokens.notion = has;
  });

/** Add a workspace from its integration's token (again: its token is replaced), then one search to say what it sees. */
export async function addNotionWorkspace(token: string): Promise<Message> {
  if (!token.trim()) return { text: t("nt.pasteToken"), ok: false };
  try {
    const added = await backend.notionAdd(token.trim());
    const others = notionWorkspaces().filter(w => w.id !== added.id);
    commit(await backend.setSettings(withWorkspaces(current(), [...others, added])));
    tokensChanged(true);
    const found = (await backend.integrationCall("notion", "POST", "/v1/search", { page_size: 100 }, added.id)) as {
      results?: unknown[];
      has_more?: boolean;
    };
    const count = found.results?.length ?? 0;
    const shared = found.has_more ? `${count}+` : String(count);
    return count
      ? { text: t("nt.connected", { name: added.name, count: shared }), ok: true }
      : { text: t("nt.nothingShared", { name: added.name }), ok: false };
  } catch (error) {
    return { text: String(error), ok: false };
  }
}
/** Remove a workspace: its token out of the keychain, out of the list. Projects linked to its pages keep their link
 *  (it shows as linked, and works again once the workspace is added back). */
export async function removeNotionWorkspace(id: string): Promise<Message | null> {
  try {
    await backend.notionRemove(id);
    const rest = notionWorkspaces().filter(w => w.id !== id);
    commit(await backend.setSettings(withWorkspaces(current(), rest)));
    tokensChanged(rest.length > 0);
    return null;
  } catch (error) {
    return { text: String(error), ok: false };
  }
}

/** What a vault project can be linked to: the pages and databases shared with Relay in every workspace, each
 *  workspace's most recently edited first. A workspace that fails is left out. */
export async function notionTargets() {
  const lists = await Promise.all(
    notionWorkspaces().map(w =>
      backend
        .integrationCall(
          "notion",
          "POST",
          "/v1/search",
          { page_size: 100, sort: { direction: "descending", timestamp: "last_edited_time" } },
          w.id,
        )
        .then(answer => refsOf(answer, w.id))
        .catch(() => [] as NotionRef[]),
    ),
  );
  return lists.flat();
}
/** Link a vault project to a Notion page or database, or unlink it (null). */
export function linkNotion(project: string, ref: NotionRef | null) {
  const notion = { ...current().notion };
  if (ref) notion[project] = ref;
  else delete notion[project];
  return save({ ...current(), notion });
}
