import { t } from "../../shared/i18n";
import { fill, prompts } from "../../shared/prompts";
import { noMarkers } from "../../domain/conversations/files";
import { handoffHistory } from "../../domain/conversations/handoff";
import { NO_MAIL } from "../../domain/conversations/relay";
import * as backend from "../../infrastructure/backend";
import { agentOf, chatAgent } from "../agents/agents";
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
  await ensureHistory(from);
  // it read mail after this one was made, on an agent that may not hold any
  if (cs().chats[from]?.fromMail && !agentOf(chatAgent(key))?.caps.control) throw new Error(NO_MAIL);
  const worktrees = await backend.shareWorktrees(from, key);
  // the old agent would do the same work again once its limit resets
  if (cs().retries[from]) backend.retryCancel(from);
  const mail = !!cs().chats[from]?.fromMail;
  if (mail)
    set(draft => {
      if (draft.chats[key]) draft.chats[key].fromMail = true;
    });
  const { text, left } = handoffHistory(cs().messages[from] ?? []);
  const note = fill(prompts.conversation.continueIn, {
    agent: agentOf(chatAgent(from))?.name ?? chatAgent(from),
    title: noMarkers(label(from)),
    worktrees: worktrees.join(", ") || "none",
    left,
    key: from,
    history: text,
  });
  return { text: `<relay-note>${note}</relay-note>\n\n`, mail };
}
