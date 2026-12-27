import { t } from "../../shared/i18n";
import { fill, prompts, untrusted } from "../../shared/prompts";
import { noMarkers } from "../../domain/conversations/files";
import { handoffHistory } from "../../domain/conversations/handoff";
import { cannotSend } from "../../domain/conversations/relay";
import { chatVault } from "../../domain/conversations/rules";
import * as backend from "../../infrastructure/backend";
import { agentOf, chatAgent } from "../agents/agents";
import { useWorkspaceStore } from "../workspace/store";
import { saveChats } from "./chats";
import { ensureHistory } from "./history";
import { label } from "./selectors";
import { useConversationsStore } from "./store";

const cs = () => useConversationsStore.getState();
const set = useConversationsStore.setState;

/** The history is with the agent, or gone for good: the next message goes without it. */
export function endHandoff(key: string) {
  if (!cs().chats[key]?.handoff) return;
  set(draft => {
    delete draft.chats[key].handoff;
  });
  saveChats();
}

/** What goes in front of the first message of conversation `key`, which goes on from another one (`continues`): that
 *  one's history as it is now, for the agent only (agent_core::envelope strips it from what shows). `mail`: that one
 *  holds mail text, so this one does too. */
export async function handoffNote(key: string): Promise<{ text: string; mail: boolean }> {
  const from = cs().chats[key]?.continues ?? "";
  if (!cs().chats[from]) {
    endHandoff(key);
    throw new Error(t("continue.gone"));
  }
  // moved to another workspace before its first message: what was said in this one stays here
  const { snap } = useWorkspaceStore.getState();
  if (chatVault(cs().chats[from], snap) !== chatVault(cs().chats[key], snap)) {
    endHandoff(key);
    throw new Error(t("continue.elsewhere"));
  }
  await ensureHistory(from);
  // it may have read mail after this one was made
  const mail = !!cs().chats[from]?.fromMail;
  const no = mail && cannotSend(cs(), cs().chats[key], mail, !!agentOf(chatAgent(key))?.caps.control);
  if (no) throw new Error(no);
  const worktrees = await backend.shareWorktrees(from, key);
  // the old agent would do the same work again once its limit resets
  if (cs().retries[from]) backend.retryCancel(from);
  if (mail)
    set(draft => {
      if (draft.chats[key]) draft.chats[key].fromMail = true;
    });
  const { text, left } = handoffHistory(cs().messages[from] ?? []);
  const note = fill(prompts.conversation.continueIn, {
    agent: agentOf(chatAgent(from))?.name ?? chatAgent(from),
    title: noMarkers(label(from)).replace(/\s+/g, " "),
    worktrees: worktrees.join(", ") || "none",
    left,
    key: from,
    history: untrusted("history", text),
  });
  return { text: `<relay-note>${note}</relay-note>\n\n`, mail };
}
