import { inWorkspace, chatVault } from "../../domain/conversations/rules";
import { isCoordKey, listedInSidebar } from "../../domain/orchestrator/rules";
import * as backend from "../../infrastructure/backend";
import { activeFolder } from "../navigation/workspaces";
import { useOrchestratorStore } from "../orchestrator/store";
import { settings } from "../settings/settings";
import { useWorkspaceStore } from "../workspace/store";
import { useConversationsStore } from "./store";

export type { ChatHit } from "../../infrastructure/backend";

/** What was said in the conversations `keys` (the backend's index of their transcripts), best first. */
export const searchChats = (query: string, keys: string[]) => backend.searchChats(query, keys);
/** Brings the index up to date before anything is typed: the very first time it reads every transcript. */
export const warmChatSearch = () => void backend.searchChats("", []).catch(console.error);

/** The conversations the sidebar's search looks in: the open ones of the workspace shown, and the whole archive. */
export function sidebarSearched() {
  const { snap } = useWorkspaceStore.getState();
  const { workers } = useOrchestratorStore.getState();
  return Object.values(useConversationsStore.getState().chats)
    .filter(chat => !chat.draft && !isCoordKey(chat.key))
    .filter(
      chat =>
        chat.closed ||
        (listedInSidebar(chat, workers) && inWorkspace(chatVault(chat, snap), activeFolder(), settings())),
    )
    .map(chat => chat.key);
}
