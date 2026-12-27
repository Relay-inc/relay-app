import { t } from "../../shared/i18n";
import type { AgentStatus } from "../../domain/agents/types";
import { fencedAgent } from "../../domain/agents/rules";
import { unanswered } from "../../domain/conversations/handoff";
import { isOrchKey } from "../../domain/orchestrator/rules";
import { agentOf, chatAgent, onAgents } from "../agents/agents";
import { select } from "../navigation/navigation";
import { otherVaultOf } from "../workspace/vault";
import { attachPaths, typeInto } from "./actions";
import { startChat } from "./chats";
import { useDraftsStore } from "./drafts";
import { ensureHistory } from "./history";
import { label } from "./selectors";
import { useConversationsStore } from "./store";

const cs = () => useConversationsStore.getState();

/** The agents a conversation can go on with in a new one: those switched on that may run where it runs. None while it
 *  works, for the orchestrator's, and for one on a machine (its files are there, the new one starts on this Mac). */
export function continueAgents(key: string): AgentStatus[] {
  const { chats, status, outside, machines } = cs();
  const conversation = chats[key];
  if (!conversation || conversation.draft || isOrchKey(key)) return [];
  if (status[key] === "busy" || key in outside || machines[key]) return [];
  const other = !!otherVaultOf(conversation);
  return onAgents().filter(
    agent =>
      agent.id !== chatAgent(key) &&
      fencedAgent(agent.id, other) === agent.id &&
      (!conversation.fromMail || agent.caps.control),
  );
}

/** A new conversation on `agent` that goes on from `from`: the history goes along with its first message (handoff.ts).
 *  A message the old agent did nothing with is in the composer, nothing is sent by itself. */
export async function continueIn(from: string, agent: string) {
  await ensureHistory(from).catch(() => {}); // sending reads it again, and says why when it cannot
  const old = cs().chats[from];
  if (!old) return;
  const key = startChat(old.project, {
    title: label(from),
    note: t("continue.note", { agent: agentOf(agent)?.name ?? agent }),
    provider: agent,
    vault: old.vault,
    folder: old.folder,
    fromMail: old.fromMail,
    continues: from,
  });
  useDraftsStore.setState(draft => {
    draft.machine[key] = ""; // this Mac, where its files are
  });
  await select(key);
  const last = unanswered(cs().messages[from] ?? []);
  const text = last?.text || (cs().retries[from] ? t("continue.goOn") : "");
  if (text) typeInto(key, text);
  if (last?.files?.length) await attachPaths(last.files, key);
}

/** The conversation this one goes on from, and the newest one that goes on from it, for the links in the log. */
export function continuedOf(key: string) {
  const { chats } = cs();
  const link = (other: string) => ({
    key: other,
    title: label(other),
    agent: agentOf(chatAgent(other))?.name ?? "",
    closed: !!chats[other].closed,
  });
  const from = chats[key]?.continues;
  const next = Object.values(chats)
    .filter(chat => chat.continues === key && !chat.draft)
    .sort((a, b) => b.at - a.at)[0];
  return { from: from && chats[from] ? link(from) : null, next: next ? link(next.key) : null };
}
