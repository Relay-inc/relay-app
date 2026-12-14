import type { AgentEvent, PickKind } from "../../domain/agents/types";
import {
  fencedAgent,
  inheritedOf,
  knownCaps,
  knownTextOnly,
  picksOf,
  pickKey,
  seeDefaults,
} from "../../domain/agents/rules";
import { isTerminal } from "../../domain/navigation/keys";
import * as backend from "../../infrastructure/backend";
import { storage } from "../../infrastructure/storage";
import { useConversationsStore } from "../conversations/store";
import { useNavigationStore } from "../navigation/store";
import { loadCommands } from "../conversations/commands";
import { otherVaultOf } from "../workspace/vault";
import { fastKey, seenKey, useAgentsStore } from "./store";

// The agent providers as the backend reports them, and the composer's agent, model and effort for the open conversation.
const as = () => useAgentsStore.getState();

/** Detection runs each CLI once: not awaited at the start. */
export const loadAgents = () =>
  backend
    .agentsStatus()
    .then(status =>
      useAgentsStore.setState(draft => {
        draft.status = status;
        draft.loaded = true;
      }),
    )
    .then(loadCommands)
    .catch(e => console.error(e));
export const onAgents = () => as().status.providers.filter(x => x.on);
export const agentOf = (id: string) => as().status.providers.find(x => x.id === id);
/** A conversation's agent: its own, else the default. Terminal sessions are Claude Code's, and in another vault than
 *  the main one only a fenced agent runs (`fencedAgent`). */
export function chatAgent(chatKey: string) {
  const conversation = useConversationsStore.getState().chats[chatKey];
  if (isTerminal(chatKey)) return "claude";
  return fencedAgent(conversation?.provider || as().status.default || "claude", !!otherVaultOf(conversation));
}
/** What a conversation's agent can do; before the providers are known, what the built-in ones are known for. */
export const chatCaps = (chatKey: string) => agentOf(chatAgent(chatKey))?.caps ?? knownCaps(chatAgent(chatKey));
/** The slash commands of a conversation's agent that take no attachments. */
export const chatTextOnly = (chatKey: string) =>
  agentOf(chatAgent(chatKey))?.textOnly ?? knownTextOnly(chatAgent(chatKey));
/** The agent a PR review starts on: the one picked last while it is still switched on, else the default. */
export const reviewAgent = () =>
  onAgents().some(x => x.id === as().review) ? as().review : as().status.default || "claude";
export function setReviewAgent(id: string) {
  storage.set("review.agent", id);
  useAgentsStore.setState(draft => {
    draft.review = id;
  });
}
/** The switched-on agents that can read a diff in one call without tools: the review screen's. */
export const writeAgents = () => onAgents().filter(x => x.caps.write);
/** The review screen's first pass: the PR review pick when that agent can, else the first that can. */
export const reviewWriter = () => {
  const writers = writeAgents();
  return writers.some(x => x.id === reviewAgent()) ? reviewAgent() : (writers[0]?.id ?? "claude");
};
/** The providers whose limits and tokens the usage view lists; Claude's alone until they are known. */
export const usageAgents = () =>
  as().loaded ? onAgents().map(x => ({ id: x.id, limits: x.caps.limits })) : [{ id: "claude", limits: true }];
/** The model or effort choices of a conversation's agent and the one picked (a stale pick reads as the default); the
 *  composer's is the open conversation. */
export function picks(kind: PickKind, chatKey = useNavigationStore.getState().selected) {
  const id = chatAgent(chatKey);
  return picksOf(as().status, id, kind, as().picked[pickKey(kind, id)] ?? "");
}
/** A `resolved` event: what the CLI runs on when the conversation left it the choice. */
export function sawDefaults(id: string, e: Extract<AgentEvent, { type: "resolved" }>) {
  const seen = seeDefaults(as().seen[id] ?? {}, e);
  storage.set(seenKey(id), seen);
  useAgentsStore.setState(draft => {
    draft.seen[id] = seen;
  });
}
/** The label of the inherited choice, once a conversation has shown it. */
export function inherited(kind: PickKind, chatKey = useNavigationStore.getState().selected) {
  const model = picks("model", chatKey).value;
  return inheritedOf(as().seen[chatAgent(chatKey)] ?? {}, kind, { model, list: picks(kind, chatKey).list });
}
export function setPick(kind: PickKind, value: string) {
  const { key } = picks(kind);
  storage.set(key, value);
  useAgentsStore.setState(draft => {
    draft.picked[key] = value;
  });
}
/** Fast mode, the composer's last choice per agent like the model and effort picks (stored as "1" or ""). */
export const fastOn = (chatKey = useNavigationStore.getState().selected) => !!as().picked[fastKey(chatAgent(chatKey))];
export function setFast(on: boolean) {
  const key = fastKey(chatAgent(useNavigationStore.getState().selected));
  storage.set(key, on ? "1" : "");
  useAgentsStore.setState(draft => {
    draft.picked[key] = on ? "1" : "";
  });
}
/** Why the fast mode asked for does not run, once Claude Code has said so ("" while it does). */
export const fastWhy = (chatKey = useNavigationStore.getState().selected) => as().fastWhy[chatKey] ?? "";
/** A `fast` event: Claude Code's state and, when it is not on, its reason. */
export function sawFast(key: string, e: Extract<AgentEvent, { type: "fast" }>) {
  useAgentsStore.setState(draft => {
    draft.fastWhy[key] = e.state === "on" ? "" : e.reason || e.state;
  });
}
