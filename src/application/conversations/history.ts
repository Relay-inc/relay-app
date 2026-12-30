import { t } from "../../shared/i18n";
import { produce } from "immer";
import type { AgentEvent } from "../../domain/agents/types";
import type { Item } from "../../domain/conversations/types";
import {
  adoptOwnedTurns,
  attachLate,
  contextOf,
  toItems,
  trackTimes,
  doneText,
  push,
  settleWaiting,
  unwritten,
  withLive,
} from "../../domain/conversations/events";
import { UNTITLED } from "../../domain/conversations/rules";
import { lastTurnIs } from "../../domain/orchestrator/rules";
import { isTerminal, termSid } from "../../domain/navigation/keys";
import * as backend from "../../infrastructure/backend";
import { useNavigationStore } from "../navigation/store";
import { request } from "../navigation/requests";
import { useConversationsStore } from "./store";
import { imageUrl, releaseReplaced } from "./images";
import { saveChats } from "./chats";
import { lastAi } from "./selectors";
import { flush, notify } from "./events";

// The transcripts behind a conversation: its history when it opens, a terminal session followed, and a turn that
// runs in a process this page gets no events from.
const cs = () => useConversationsStore.getState();
const set = useConversationsStore.setState;

/** A terminal conversation: first the whole transcript, then only what was added since the last read. */
export async function tailTerm(key: string): Promise<boolean> {
  const from = cs().termOffset[key];
  const transcript = await backend.historySid(termSid(key), from ?? 0);
  // another read got here first: what this one holds is on screen already, the next one goes on from there
  if (cs().termOffset[key] !== from) return false;
  const fresh = from === undefined;
  const added = toItems(transcript.items, imageUrl, t);
  set(draft => {
    draft.termOffset[key] = transcript.next;
    if (fresh) draft.messages[key] = added;
    else {
      attachLate(draft.messages[key] ?? [], transcript.items, imageUrl);
      if (added.length) draft.messages[key].push(...added);
    }
  });
  return fresh || added.length > 0;
}
/** The transcripts being read, by conversation: what it showed when the read began, and the read that comes after it. */
type Read = { shown: Set<Item>; own: Promise<void>; next?: Promise<void> };
const reads = new Map<string, Read>();

/** The conversation's history from its transcript, once (`fresh` reads it again). Messages only live events made
 *  (`partial`) do not count as read. One read at a time: a fresh one asked for meanwhile comes after it, once. */
export async function ensureHistory(key: string, fresh = false): Promise<void> {
  if (isTerminal(key)) {
    if (!cs().messages[key] || fresh) await tailTerm(key);
    return;
  }
  const running = reads.get(key);
  if (running && fresh) return (running.next ??= running.own.catch(() => {}).then(() => ensureHistory(key, true)));
  if (cs().messages[key] && !cs().partial.has(key) && !fresh) return;
  if (running) return running.own;
  const shown = new Set(cs().messages[key]);
  const read: Read = {
    shown,
    own: readHistory(key, shown).finally(() => {
      reads.delete(key);
      set(draft => {
        draft.loading.delete(key);
      });
    }),
  };
  reads.set(key, read);
  // it failed, but the one after it may not
  await read.own.catch((error: unknown) => {
    if (!read.next) throw error;
    return read.next;
  });
}
/** What came while the app was away, or before it followed, is only in the transcript: read it again. Not for a
 *  conversation that was not opened yet, which reads it when it opens. */
export function rereadHistory(key: string) {
  const read = reads.get(key);
  if (!read && !cs().messages[key]) return;
  // the ends of turns that were replayed: the transcript on its way has those turns
  for (const item of cs().messages[key] ?? []) if (item.kind === "done" || item.kind === "err") read?.shown.add(item);
  void ensureHistory(key, true).catch(() => {});
}
async function readHistory(key: string, shown: Set<Item>) {
  set(draft => {
    draft.loading.add(key);
  });
  const history = await backend.history(key);
  flush();
  const before = cs().messages[key] ?? [];
  const read = toItems(history, imageUrl, t);
  const last = before.filter(item => shown.has(item));
  const since = before.filter(item => !shown.has(item));
  const items = withLive(read, [...unwritten(read, last, cs().status[key] === "busy"), ...since]);
  const context = contextOf(history, cs().chats[key]?.window);
  let retitled = false;
  set(draft => {
    draft.messages[key] = items;
    settleWaiting(draft, key, read);
    draft.partial.delete(key);
    draft.loading.delete(key); // with its messages: that is how the phone knows they came
    if (context) draft.context[key] = context;
    const firstMessage = items.find(item => item.kind === "me");
    const conversation = draft.chats[key];
    if (conversation && UNTITLED.includes(conversation.title) && firstMessage) {
      conversation.title = (firstMessage.text || t("chat.image")).slice(0, 48);
      retitled = true;
    }
  });
  releaseReplaced([...before, ...read], items);
  if (retitled) saveChats();
}

/** Relay wrote a user turn itself (a worker's brief, a report into the coordinator): it shows and counts as a turn, like
 *  one sent from the composer, and the agent's events follow. */
export async function relayWrote(key: string, text: string) {
  // a conversation not read yet gets its transcript first, the events that follow land on top of it
  await ensureHistory(key).catch(() => {});
  flush();
  set(draft => {
    // the transcript just read may hold this turn already
    if (!lastTurnIs(draft.messages[key], text)) push(draft, key, { kind: "me", text, at: Date.now() });
    draft.status[key] = "busy";
    draft.queued[key] = (draft.queued[key] || 0) + 1;
  });
  if (key === useNavigationStore.getState().selected) request("scroll-bottom");
}

// ---------- a turn this page did not start: after a reload of the page (the app's process still sends its events, only
// the dots are missing) or after an app restart (the process lives on without the app, the transcript is followed).
// Only for a conversation the page knows nothing about yet, so a late "busy" never brings back the dots of a finished turn.
export async function syncBusy() {
  const liveAgents = new Map(cs().agentsList.map(agent => [`${agent.provider}:${agent.sessionId}`, agent]));
  const running = await backend.running().catch(() => ({}) as Record<string, number>);
  // the app's own process table knows the active turns, also of a fresh process that has not named its session yet;
  // the CLIs' session lists only describe what is persisted
  let owned = new Set<string>();
  let adopted: string[] = [];
  set(draft => {
    ({ owned, adopted } = adoptOwnedTurns(draft, running));
  });
  // the events that follow land on top of the transcript
  await Promise.all(adopted.map(key => ensureHistory(key).catch(() => {})));
  for (const [key, conversation] of Object.entries(cs().chats)) {
    const session = cs().sidOf[key];
    if (conversation.closed || owned.has(key) || !session) continue;
    const busy = liveAgents.get(`${session.provider}:${session.sid}`)?.status === "busy";
    // one that cannot be read is tried again with the next poll, the others go on
    if (busy && cs().status[key] === undefined)
      await adoptRunningTurn(key, session.provider, session.sid).catch(() =>
        set(draft => {
          delete draft.status[key];
        }),
      );
    else if (!busy && key in cs().outside) await finishOutsideTurn(key).catch(() => {});
  }
}
async function adoptRunningTurn(key: string, provider: string, sid: string) {
  set(draft => {
    draft.status[key] = "busy";
  });
  const transcript = await backend.historySid(sid, 0, provider);
  set(draft => {
    draft.messages[key] = toItems(transcript.items, imageUrl, t);
    draft.partial.delete(key);
    draft.outside[key] = transcript.next;
    trackTimes(draft, key, transcript.items);
  });
}
async function finishOutsideTurn(key: string) {
  await tailOutside(key);
  set(draft => {
    delete draft.outside[key];
    draft.status[key] = "idle";
    const span = draft.outsideAt[key];
    delete draft.outsideAt[key];
    push(draft, key, {
      kind: "done",
      text: doneText(span && span.to > span.from ? (span.to - span.from) / 1000 : 0, t),
      at: span?.to || Date.now(),
    });
    if (key !== useNavigationStore.getState().selected) draft.unseen.add(key);
  });
  notify(key, lastAi(key));
}
/** What a turn running outside the app added to its transcript since the last read. */
export async function tailOutside(key: string): Promise<void> {
  const { sid, provider } = cs().sidOf[key];
  const from = cs().outside[key];
  const transcript = await backend.historySid(sid, from, provider);
  if (!(key in cs().outside)) return;
  // another read got here first: read on from where it ended, this one may be the turn's last
  if (cs().outside[key] !== from) return tailOutside(key);
  const added = toItems(transcript.items as AgentEvent[], imageUrl, t);
  set(draft => {
    draft.outside[key] = transcript.next;
    trackTimes(draft, key, transcript.items);
    attachLate(draft.messages[key] ?? [], transcript.items, imageUrl);
    if (added.length) draft.messages[key].push(...added);
  });
}

/** A subagent's transcript from byte offset `from` as items, and where to continue (its page follows it). `late` gives
 *  the items shown before it the results that came in this piece. */
export async function readAgent(key: string, id: string, from: number) {
  const transcript = await backend.agentHistory(key, id, from);
  const late = (shown: Item[]) => produce(shown, draft => attachLate(draft, transcript.items, imageUrl));
  return { items: toItems(transcript.items, imageUrl, t), next: transcript.next, late };
}
