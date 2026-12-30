import { t } from "../../shared/i18n";
import { WAIT } from "../../domain/navigation/views";
import { decisionOf } from "../../domain/conversations/rules";
import { attachedIn, readsAttached } from "../../domain/conversations/files";
import { push } from "../../domain/conversations/events";
import type { Pending } from "../../domain/conversations/types";
import * as backend from "../../infrastructure/backend";
import { singleFlight } from "../../shared/single-flight";
import { useConversationsStore, type ConversationsState } from "./store";
import { terminalSessions } from "./selectors";
import { flush, notify } from "./events";
import { syncBusy } from "./history";

// Polling, started once at boot: pending questions often, sessions and the vault now and then.
const cs = () => useConversationsStore.getState();
const set = useConversationsStore.setState;

/** The cards answered from here, by the user or by the app itself: a poll that asked before that still has them. */
export const answeredHere = new Set<string>();
// reading what the user attached in that conversation needs no card: the drop was the ask. It shows as allowed.
function allowAttachedReads(pending: Pending[]) {
  return pending.filter(request => {
    if (answeredHere.has(request.id)) return false;
    if (!readsAttached(request, attachedIn(cs().messages[request.project]))) return true;
    answeredHere.add(request.id);
    backend.answer(request.id, decisionOf(request, "allow")!).catch(() => answeredHere.delete(request.id));
    flush();
    set(draft => {
      push(draft, request.project, {
        kind: "allowed",
        text: String(request.input.file_path ?? request.input.path),
        at: Date.now(),
      });
    });
    return false;
  });
}
/** Permission cards and questions waiting; a new one gives a banner (not the ones already waiting at start). */
export const pollPending = singleFlight(async () => {
  const next = allowAttachedReads(await backend.pending());
  if (JSON.stringify(next.map(x => x.id)) === JSON.stringify(cs().pendingList.map(x => x.id))) return;
  const known = new Set(cs().pendingList.map(x => x.id));
  if (cs().pendingPolled) {
    for (const request of next.filter(x => !known.has(x.id))) {
      notify(
        cs().chats[request.project] ? request.project : WAIT,
        request.input?.questions?.[0]?.question || t("notify.isWaiting", { tool: request.tool_name }),
      );
    }
  }
  set(draft => {
    const now = Date.now();
    draft.pendingAt = Object.fromEntries(next.map(x => [x.id, draft.pendingAt[x.id] ?? now]));
    draft.pendingList = next;
    draft.pendingPolled = true;
  });
});
/** The subagents of every open conversation and terminal session. */
export async function pollSubs() {
  const keys = [
    ...Object.values(cs().chats)
      .filter(conversation => !conversation.draft && !conversation.closed)
      .map(conversation => conversation.key),
    ...terminalSessions().map(session => session.key),
  ];
  const next = await backend.subagents(keys).catch(() => cs().subs);
  if (JSON.stringify(next) === JSON.stringify(cs().subs)) return;
  set(draft => {
    draft.subs = next;
  });
}
const unchanged = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);
/** The providers' sessions as polled: only what changed is written, so the 2 and 10 s polls redraw nothing when idle. */
export function setSessions(next: Partial<Pick<ConversationsState, "agentsList" | "appSids" | "sidOf" | "machines">>) {
  const now = cs();
  const changed = (Object.keys(next) as (keyof typeof next)[]).filter(field => !unchanged(next[field], now[field]));
  if (!changed.length) return;
  set(draft => {
    for (const field of changed) Object.assign(draft, { [field]: next[field] });
  });
}
let agentsAt = 0;
/** The providers' sessions; the polls that ask while one is running share its answer (the backend spawns processes for it). */
export const fetchAgents = singleFlight(() => {
  agentsAt = Date.now();
  return backend.agents();
});
/** The providers' sessions, which of them the app started, and each app conversation's session. */
export async function pollAgents() {
  const [agentsList, appSids, sidOf, machines] = await Promise.all([
    fetchAgents(),
    backend.appSids(),
    backend.appSessions().catch(() => cs().sidOf),
    backend.chatMachines().catch(() => cs().machines), // older backends have no machines
  ]);
  setSessions({ agentsList, appSids, sidOf, machines });
  await syncBusy();
}
export const agentsStale = () => Date.now() - agentsAt > 4000;
/** Whether the 10 s poll asks: always, or once a minute with the window hidden. */
export const agentsDue = (hidden: boolean) => !hidden || Date.now() - agentsAt > 55000;
/** The machines for the composer's pick, while a conversation's composer shows: the backend
 *  answers from what its poller heard, so this is cheap to call every few seconds. */
export async function pollMachines() {
  const list = await backend.machinesList().catch(() => null); // older backends have no machines_list
  if (!list || unchanged(list, cs().machineList)) return;
  set(draft => {
    draft.machineList = list;
  });
}
