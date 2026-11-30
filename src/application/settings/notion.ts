import type { Message } from "../../domain/settings/types";
import * as backend from "../../infrastructure/backend";
import { t } from "../../shared/i18n";
import { useSettingsStore } from "./store";
import { commit } from "./window";

// Settings for Notion: an internal integration's token on its page in Integrations. The token goes to the keychain
// (vault-app.notion/token) and never comes back; the integration sees only the pages shared with it in Notion.

const current = () => useSettingsStore.getState().settings;

/** Save the token when typed, switch Notion on, then one search to show it works and how much is shared. */
export async function saveNotion(token: string): Promise<Message> {
  try {
    if (token.trim()) await backend.integrationToken("notion", token.trim());
    const hasToken = await backend.integrationHasToken("notion");
    useSettingsStore.setState(draft => {
      draft.integrations.tokens.notion = hasToken;
    });
    commit(
      await backend.setSettings({ ...current(), integrations: { ...current().integrations, notion: { on: true } } }),
    );
    const found = (await backend.integrationCall("notion", "POST", "/v1/search", { page_size: 100 })) as {
      results?: unknown[];
      has_more?: boolean;
    };
    const count = found.results?.length ?? 0;
    return count
      ? { text: t("nt.connected", { count: found.has_more ? `${count}+` : String(count) }), ok: true }
      : { text: t("nt.nothingShared"), ok: false };
  } catch (error) {
    return { text: String(error), ok: false };
  }
}
