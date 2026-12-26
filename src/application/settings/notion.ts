import { schemaOf, type FieldPick, type MeetingFields, type MeetingsTarget } from "../../domain/notion/meetings";
import { refsOf, workspacesOf, type NotionRef, type NotionWorkspace } from "../../domain/notion/rules";
import type { Message, Settings } from "../../domain/settings/types";
import * as backend from "../../infrastructure/backend";
import { t } from "../../shared/i18n";
import { useSettingsStore } from "./store";
import { save, store } from "./window";

// Settings for Notion: one internal integration per Notion workspace, each with its own token, on Notion's page in
// Integrations. A token goes to the keychain (vault-app.notion, account ws.<id>, src-tauri/src/notion.rs) and never comes
// back; settings.json lists the workspaces as `integrations.notion.workspaces`. Each integration sees only the pages shared
// with it. The page or database a vault project is linked to is in Settings › Projects (`notion.<vault project>`).

const current = () => useSettingsStore.getState().settings;
/** The connected workspaces, in the order they were added. */
export const notionWorkspaces = (settings: Settings = current()) => workspacesOf(settings.integrations.notion);
// lists and objects in an integration's config (workspaces, meetings): the Rust side reads them, IntegrationConfig
// only types scalars
const withNotion = (settings: Settings, patch: Record<string, unknown>): Settings => ({
  ...settings,
  integrations: { ...settings.integrations, notion: { ...settings.integrations.notion, ...patch } as never },
});
const withWorkspaces = (settings: Settings, workspaces: NotionWorkspace[], on: boolean) =>
  withNotion(settings, { on, workspaces });
/** Where every meeting goes ("Meetings go to"), null when each goes under its project's page. */
export const meetingsTargetOf = (settings: Settings = current()) =>
  ((settings.integrations.notion as { meetings?: MeetingsTarget } | undefined)?.meetings ??
    null) as MeetingsTarget | null;
/** Set where every meeting goes, or null; picking another target starts its fields from automatic again. */
export const setMeetingsTarget = (ref: NotionRef | null) => save(withNotion(current(), { meetings: ref ?? undefined }));
/** One field of the meetings database picked by hand (a property name, null to leave it empty), or automatic again. */
export function setMeetingField(field: keyof MeetingFields, pick: FieldPick) {
  const target = meetingsTargetOf();
  if (!target) return;
  const fields = { ...target.fields };
  if (pick === undefined) delete fields[field];
  else fields[field] = pick;
  return save(withNotion(current(), { meetings: { ...target, fields } }));
}
/** A database's properties, read with its workspace's token. */
export const notionSchema = async (ref: NotionRef) =>
  schemaOf(await backend.integrationCall("notion", "GET", `/v1/data_sources/${ref.id}`, null, ref.workspace));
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
    await store(withWorkspaces(current(), [...others, added], true));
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
    // one that goes never switches a disconnected Notion on again
    const on = current().integrations.notion?.on === true && rest.length > 0;
    await store(withWorkspaces(current(), rest, on));
    tokensChanged(rest.length > 0);
    return null;
  } catch (error) {
    return { text: String(error), ok: false };
  }
}

/** What a vault project can be linked to: the pages and databases shared with Relay in every workspace whose title has
 *  `query` (all when empty), each workspace's most recently edited first, 100 per workspace. A workspace that fails is
 *  left out. */
export async function notionTargets(query = "") {
  const lists = await Promise.all(
    notionWorkspaces().map(w =>
      backend
        .integrationCall(
          "notion",
          "POST",
          "/v1/search",
          { query, page_size: 100, sort: { direction: "descending", timestamp: "last_edited_time" } },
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

// ---------- Sign in with Notion (OAuth): the user's own OAuth connection, its client in the keychain
/** The redirect URI the OAuth connection in Notion must list (src-tauri/src/notion.rs REDIRECT, a page on GitHub Pages). */
export const NOTION_REDIRECT = "https://relay-inc.github.io/relay-app/notion/callback.html";
/** Notion back from a sign-in (lib.rs notion_signed_in): the workspace's name, or why it failed. */
export const onNotionSignedIn = backend.onNotionSignedIn;
/** Whether a client is kept. */
export const notionClientStored = () => backend.notionOauthClient().catch(() => false);
/** Keep the OAuth connection's client ID and secret. */
export async function saveNotionClient(id: string, secret: string): Promise<Message> {
  if (!id.trim() || !secret.trim()) return { text: t("nt.oauth.both"), ok: false };
  try {
    await backend.notionOauthClient(id.trim(), secret.trim());
    return { text: t("nt.oauth.saved"), ok: true };
  } catch (error) {
    return { text: String(error), ok: false };
  }
}
/** Open Notion's sign-in in the browser; how it went comes back through `onNotionSignedIn`. */
export async function signInWithNotion(): Promise<Message> {
  try {
    await backend.notionOauthStart();
    return { text: t("nt.oauth.inBrowser"), ok: true };
  } catch (error) {
    return { text: String(error), ok: false };
  }
}
