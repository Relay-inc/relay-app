import type { AgentEvent } from "../agents/types";
import type { ConversationsState, Translate } from "./state";
import type { ContextUse, Item, ToolInput } from "./types";
import { formatDuration, ktokens, lastAi } from "./rules.ts";
import { FILE_TOOLS } from "../git/git.ts";
import { cleanCommands } from "./commands.ts";
import { splitFiles } from "./files.ts";
import { isRelayTurn } from "../orchestrator/rules.ts";
import { goesNext } from "./queue.ts";
import { applyTasks, endTask } from "./tasks.ts";

// The agent processes' events (normalised by their provider, packages/agent-core) as a reducer over the conversations
// state, and the transcripts behind a conversation as items. Pure: what needs the outside (a banner, saving, a vault
// read) comes back as an effect for application/conversations to run.

type EventOf<Type extends AgentEvent["type"]> = Extract<AgentEvent, { type: Type }>;

export const IMG_OK = ["image/png", "image/jpeg", "image/gif", "image/webp"];

/** What the reducer reads from outside the state. */
export type EventEnv = {
  t: Translate;
  selected: string;
  now: number;
  /** an image a tool returned as something to show (a blob url) */
  imageUrl: (mediaType: string, data: string) => string;
};
/** What the reducer asks for after an event. */
export type Effect =
  | { kind: "save-chats" }
  | { kind: "notify"; key: string; body: string }
  | { kind: "snapshot" }
  | { kind: "send-held"; key: string }
  | { kind: "artifact"; key: string; url: string };

/** The conversation's items; one not read yet starts as what the live events add, which the transcript read replaces. */
function list(state: Pick<ConversationsState, "messages" | "partial">, key: string) {
  if (!state.messages[key]) {
    state.messages[key] = [];
    state.partial.add(key);
  }
  return state.messages[key];
}
export function push(state: Pick<ConversationsState, "messages" | "partial">, key: string, item: Item) {
  list(state, key).push(item);
}
// assistant text or thinking: a whole block, or a delta appended to the block before it
function pushText(items: Item[], text: string, delta: boolean, kind: "ai" | "thinking" = "ai") {
  const last = items[items.length - 1];
  if (delta && last?.kind === kind) last.text += text;
  else items.push({ kind, text });
}
const toolItem = (id: string, name: string, input: ToolInput, state: Item["state"], at: number): Item => ({
  kind: "tool",
  id,
  text: name,
  tool: { name, input },
  state,
  path: input?.file_path,
  ...(at ? { at } : {}),
});
// "Klaar" with the turn's duration when it is known
export const doneText = (seconds: number, t: Translate) =>
  seconds ? t("work.doneIn", { d: formatDuration(seconds) }) : t("work.done");

/** Claude Code's window until a turn's result names the model's (the 1M models say so there). */
export const DEFAULT_WINDOW = 200_000;
/** The window of the 1M models: the only one larger than the default. */
export const LARGE_WINDOW = 1_000_000;
/** The context after an event: tokens in use and window as they come, a compaction leaves what it kept, a reset none. */
export function applyContext(context: ContextUse | undefined, event: AgentEvent): ContextUse | undefined {
  const window = context?.window ?? DEFAULT_WINDOW;
  if (event.type === "context") return { used: event.used ?? context?.used ?? 0, window: event.window ?? window };
  if (event.type === "compacted") return event.post_tokens == null ? undefined : { used: event.post_tokens, window };
  return event.type === "reset" ? undefined : context;
}
/** The window each model reported, after `event` of a conversation running on `model`: the same object unless the
 *  event names a window the model had not. A turn names its window only in its result, so a conversation's meter
 *  takes what its model reported before until then. */
export const learnWindow = (windows: Record<string, number>, model: string | undefined, event: AgentEvent) =>
  event.type === "context" && event.window && model && windows[model] !== event.window
    ? { ...windows, [model]: event.window }
    : windows;
const compactedText = (e: EventOf<"compacted">, t: Translate) =>
  t(e.trigger === "auto" ? "compact.auto" : "compact.done") +
  (e.pre_tokens != null && e.post_tokens != null ? ` · ${ktokens(e.pre_tokens)} → ${ktokens(e.post_tokens)}` : "");
// the "compacting" line ends with the boundary; a turn that ends without one (it failed) leaves it as failed
function endCompaction(items: Item[] | undefined, state: "ok" | "err", text?: string) {
  const item = [...(items || [])].reverse().find(x => x.kind === "compact" && x.state === "run");
  if (item) Object.assign(item, { state, ...(text ? { text } : {}) });
  return !!item;
}

const ACTIVITY: AgentEvent["type"][] = ["working", "text", "thinking", "tool_call"];

/** One event of `provider`'s agent process applied to `state` (an Immer draft, changed in place). Returns the effects
 *  to run; an event the app does not show changes nothing and returns []. */
export function applyAgentEvent(
  state: ConversationsState,
  key: string,
  event: AgentEvent,
  env: EventEnv,
  provider = "claude",
): Effect[] {
  // activity can arrive after a reload before the first status poll: it shows the turn, without counting another one
  if (ACTIVITY.includes(event.type)) {
    delete state.suggestion[key];
    state.status[key] = "busy";
    // a new turn is under way: what the last one asked of the user is answered or moot
    if (state.recap[key]?.needs) state.recap[key].needs = "";
    state.queued[key] = Math.max(1, state.queued[key] || 0);
    // a turn at work that echoed nothing yet answers the oldest waiting message (a slash command never echoes), or
    // something Claude started itself (a background task done): a message sent from now on waits for its echo
    // ponytail: a turn Claude starts itself while a message waits takes that message too early
    if (!state.taken[key]) {
      takeWaiting(state, key);
      state.taken[key] ||= 1;
      state.turnAt[key] = state.messages[key]?.length ?? 0;
    }
  }
  // read only while a turn runs, so an event outside one changes nothing
  if (state.status[key] === "busy") state.heardAt[key] = env.now;
  switch (event.type) {
    case "picked":
      // a turn Relay wrote itself (orchestrator) is in the conversation already
      if (!isRelayTurn(event.text)) takeWaiting(state, key, event.text);
      else state.taken[key] = (state.taken[key] || 0) + 1;
      return [];
    case "tasks": {
      const tasks = applyTasks(state.tasks[key], event.tasks, env.now);
      if (tasks.length) state.tasks[key] = tasks;
      else delete state.tasks[key];
      return [];
    }
    case "task_progress": {
      const task = state.tasks[key]?.find(t => t.id === event.id);
      if (task) {
        if (event.tool_uses != null) task.tools = event.tool_uses;
        if (event.last_tool) task.last = event.last_tool;
        if (event.summary) task.summary = event.summary;
      }
      return [];
    }
    case "task_ended":
      if (state.tasks[key]) state.tasks[key] = endTask(state.tasks[key], event.id, event.status, env.now);
      return [];
    case "task_output":
      (state.taskOutput[key] ||= {})[event.id] = event.text;
      return [];
    case "task_summary":
      if (event.detail) state.taskLine[key] = event.detail;
      else delete state.taskLine[key];
      return [];
    case "said":
      // typed on the phone: Relay did not send it, so nothing waits for it
      push(state, key, { kind: "me", text: event.text, at: env.now });
      return [];
    case "remote": {
      const on = state.remote[key];
      if (event.url) state.remote[key] = { url: event.url, state: "ready" };
      // the bridge's state before the answer, or after Remote Control went off, is not a switch
      else if (event.on && on) on.state = event.state || on.state;
      else if (!event.on) {
        delete state.remote[key];
        if (event.state) push(state, key, { kind: "err", text: event.state.slice(0, 2000) });
      }
      return [];
    }
    case "agent_message":
      push(state, key, { kind: "agent", text: event.text, from: event.from });
      return [];
    case "commands":
      state.commands[provider] = cleanCommands(event.commands);
      return [];
    case "suggestion":
      if (state.status[key] !== "busy") state.suggestion[key] = event.text;
      return [];
    case "side_answer": {
      const pair = state.btw[key]?.find(p => p.id === event.id);
      if (pair) Object.assign(pair, { answer: event.text, error: event.error });
      return [];
    }
    case "mail_read":
      return touchedMail(state, key);
    case "draft_saved":
      push(state, key, { kind: "note", text: draftNote(event, env.t) });
      return [];
    case "reload":
      push(state, key, { kind: "note", text: env.t(event.busy ? "note.reloadBusy" : "note.reloaded") });
      return [];
    case "reset":
      delete state.suggestion[key];
      state.messages[key] = [];
      state.partial.delete(key);
      delete state.context[key];
      delete state.recap[key];
      return [];
    case "compacting":
      push(state, key, { kind: "compact", text: env.t("compact.running"), state: "run" });
      return [];
    case "woke": {
      // the turn is in the conversation already: its note goes where its first activity landed
      const items = list(state, key);
      items.splice(Math.min(state.turnAt[key] ?? items.length, items.length), 0, {
        kind: "note",
        text: env.t("chat.woke"),
      });
      return [];
    }
    case "compacted": {
      const text = compactedText(event, env.t);
      if (!endCompaction(state.messages[key], "ok", text)) push(state, key, { kind: "compact", text, state: "ok" });
      return setContext(state, key, event);
    }
    case "turn_summary":
      if (event.detail || event.needs_action) state.recap[key] = { detail: event.detail, needs: event.needs_action };
      return [];
    case "context":
      return setContext(state, key, event);
    case "resync": // the application layer rereads the transcript, nothing to show
      // the server runs no turn there: one still shown as running ended on a connection that went
      if (event.busy === false && state.status[key] === "busy") {
        state.queued[key] = 0;
        delete state.taken[key];
        state.status[key] = "idle";
        // that end sends what was held for it, as one that was heard does
        if (goesNext(state.held[key])) return [{ kind: "send-held", key }];
      }
      return [];
    case "text":
      pushText(list(state, key), event.text, event.delta);
      return [];
    case "thinking":
      pushText(list(state, key), event.text, event.delta, "thinking");
      return [];
    case "tool_call":
      return onToolCall(state, key, event, env.now);
    case "tool_result": {
      const item = state.messages[key]?.find(x => x.id === event.id);
      if (item) {
        item.state = event.error ? "err" : "ok";
        if (item.at) item.end = env.now;
      }
      return [];
    }
    case "patch": {
      const item = state.messages[key]?.find(x => x.id === event.id);
      if (item) item.hunks = event.hunks;
      return [];
    }
    case "tool_images": {
      const item = state.messages[key]?.find(x => x.id === event.id);
      if (item) item.imgs = toolImgs(event, env.imageUrl);
      return [];
    }
    case "tool_output": {
      const item = state.messages[key]?.find(x => x.id === event.id);
      if (item) item.output = event.text;
      return [];
    }
    case "artifact": {
      const item = state.messages[key]?.find(x => x.id === event.id);
      if (item) item.artifact = event.artifact;
      // the publish asked to open the page for the user, which Claude Code does only in its own UI
      return event.artifact.open ? [{ kind: "artifact", key, url: event.artifact.url }] : [];
    }
    case "sent_files": {
      const item = state.messages[key]?.find(x => x.id === event.id);
      if (item) item.sent = { files: event.files, ...(event.caption ? { caption: event.caption } : {}) };
      return [];
    }
    case "turn_end":
      return onTurnEnd(state, key, event, env);
    case "error":
    case "stderr":
      if (event.text.trim()) push(state, key, { kind: "err", text: event.text.slice(0, 2000) });
      return [];
    case "exit":
      return onProcessExit(state, key, env);
    default:
      return [];
  }
}

function setContext(state: ConversationsState, key: string, event: AgentEvent): Effect[] {
  const next = applyContext(state.context[key], event);
  if (next) state.context[key] = next;
  else delete state.context[key];
  // the window a turn reported stays with the conversation, for when its transcript is read again
  const chat = state.chats[key];
  if (event.type !== "context" || !event.window || !chat || chat.window === event.window) return [];
  chat.window = event.window;
  return [{ kind: "save-chats" }];
}

// the real recipients, independent of what the agent writes about it
function draftNote(saved: EventOf<"draft_saved">, t: Translate) {
  const cc = saved.cc || [];
  const bcc = saved.bcc || [];
  let text = t("note.draftSaved", { folder: saved.folder, to: (saved.to || []).join(", ") });
  if (cc.length) text += t("note.draftCc", { cc: cc.join(", ") });
  if (bcc.length) text += t("note.draftBcc", { bcc: bcc.join(", ") });
  return text;
}

function onToolCall(state: ConversationsState, key: string, call: EventOf<"tool_call">, now: number): Effect[] {
  // a replay after a reconnect: the transcript read meanwhile has it
  if (call.id && state.messages[key]?.some(item => item.id === call.id)) return [];
  push(state, key, toolItem(call.id, call.name, call.input, "run", now));
  // Claude Code's Artifact tool opens a page "for the user" only in its own terminal UI: under Relay it does
  // nothing, so Relay shows the page itself, in the Design drawer
  const input = call.input as { action?: unknown; url?: unknown } | null;
  if (call.name === "Artifact" && input?.action === "open" && typeof input.url === "string")
    return [{ kind: "artifact", key, url: input.url }];
  return call.name.startsWith("mcp__relay-mail__") ? touchedMail(state, key) : [];
}

/** A chat that touched mail stays marked: every later spawn of it stays on this Mac. */
function touchedMail(state: ConversationsState, key: string): Effect[] {
  const conversation = state.chats[key];
  if (!conversation || conversation.fromMail) return [];
  conversation.fromMail = true;
  return [{ kind: "save-chats" }];
}

/**
 * The oldest message waiting for Claude moves into the conversation, where Claude took it up. With the echoed text,
 * the message it matches goes in with every older one: those were taken up already, their echo never came (a picture
 * sent alone). The echo may carry more in front (mail text), so it matches on how it ends.
 */
export function takeWaiting(
  state: Pick<ConversationsState, "messages" | "partial" | "waiting" | "taken">,
  key: string,
  echoed = "",
) {
  const list = state.waiting[key];
  const end = echoed.trim();
  const hit = end ? list?.findIndex(item => item.text.trim() && end.endsWith(item.text.trim())) : -1;
  for (let i = 0; i <= Math.max(0, hit ?? 0); i++) {
    const item = list?.shift();
    if (!item) return;
    push(state, key, item);
    state.taken[key] = (state.taken[key] || 0) + 1;
  }
}
/** Every waiting message into the conversation: the process that would take them up is gone. */
export function releaseWaiting(
  state: Pick<ConversationsState, "messages" | "partial" | "waiting" | "taken">,
  key: string,
) {
  for (const item of state.waiting[key] || []) push(state, key, item);
  delete state.waiting[key];
  delete state.taken[key];
}

// a turn end answers every message its turn took up, at least the one that started it
function finishTurnInQueue(state: ConversationsState, key: string) {
  if (!state.taken[key]) takeWaiting(state, key);
  state.queued[key] = Math.max(0, (state.queued[key] || 1) - Math.max(1, state.taken[key] || 0));
  delete state.taken[key];
  state.status[key] = state.queued[key] ? "busy" : "idle";
}

/** What a turn did: its file edits, failed tools and agents, counted from the items since the last end of a turn. */
// ponytail: a failed turn pushes no "done", so the next receipt counts it too
export function receiptOf(items: Item[] | undefined, cost?: number | null): Item["receipt"] {
  const all = items || [];
  let from = all.length;
  while (from > 0 && all[from - 1].kind !== "done") from--;
  const receipt = { edits: 0, errors: 0, agents: 0, ...(cost ? { cost } : {}) };
  for (const x of all.slice(from)) {
    if (x.kind !== "tool" || !x.tool) continue;
    if (x.state === "err") receipt.errors++;
    else if (FILE_TOOLS.has(x.tool.name)) receipt.edits++;
    if (x.tool.name === "Agent" || x.tool.name === "Task") receipt.agents++;
  }
  return receipt;
}

/** A turn the agent refused because nobody is signed in (Claude Code: "Not logged in · Please run /login"; Codex: the
 *  API's "401 Unauthorized: Missing bearer or basic authentication"). */
export const needsLogin = (error?: string | null) =>
  /please run \/login|401 unauthorized: missing bearer/i.test(error ?? "");

/** The error of a turn that was interrupted (agent-core's INTERRUPTED). */
const INTERRUPTED = "interrupted";

function onTurnEnd(state: ConversationsState, key: string, end: EventOf<"turn_end">, env: EventEnv): Effect[] {
  const { t } = env;
  const effects: Effect[] = [];
  endCompaction(state.messages[key], "err");
  delete state.taskLine[key];
  // a turn that ended after a stop was over already: what is held then stays held
  const ran = state.status[key] === "busy";
  const interrupted = end.error === INTERRUPTED;
  // the user's own stop, which says so itself and leaves the queue as it is
  if (interrupted && !ran) return [];
  const failure = interrupted ? t("work.interrupted") : end.error || t("err.unknown");
  finishTurnInQueue(state, key);
  const next = ran && end.ok && !state.queued[key] && goesNext(state.held[key]);
  if (!end.ok) {
    const login = needsLogin(end.error);
    // the agent says the same in a message of its own: the card stands for both
    const items = state.messages[key];
    const last = items?.[items.length - 1];
    if (login && last?.kind === "ai" && last.text.trim() === end.error?.trim()) items?.pop();
    push(state, key, { kind: "err", text: failure, ...(login ? { login: true as const } : {}) });
  } else if (!state.queued[key])
    push(state, key, {
      kind: "done",
      text: doneText(end.duration_ms ? end.duration_ms / 1000 : 0, t),
      at: env.now,
      receipt: receiptOf(state.messages[key], end.usage?.cost),
    });
  if (next) effects.push({ kind: "send-held", key });
  else if (!state.queued[key])
    effects.push({
      kind: "notify",
      key,
      body: end.ok ? lastAi(state.messages[key], t) : failure,
    });
  if (key !== env.selected) state.unseen.add(key);
  if (state.chats[key]) {
    state.chats[key].at = env.now;
    effects.push({ kind: "save-chats" });
  }
  effects.push({ kind: "snapshot" });
  return effects;
}

function onProcessExit(state: ConversationsState, key: string, env: EventEnv): Effect[] {
  const effects: Effect[] = [];
  endCompaction(state.messages[key], "err");
  // the process took its background tasks with it
  delete state.tasks[key];
  delete state.taskLine[key];
  delete state.taskOutput[key];
  releaseWaiting(state, key);
  delete state.suggestion[key];
  // the process stopped while a turn ran: say so, the dots alone would just disappear
  if (state.status[key] === "busy") {
    push(state, key, { kind: "err", text: env.t("work.interrupted") });
    effects.push({ kind: "notify", key, body: env.t("work.interrupted") });
  }
  state.queued[key] = 0;
  state.status[key] = "idle";
  // Remote Control ran in the process
  delete state.remote[key];
  return effects;
}

const toolImgs = (event: EventOf<"tool_images">, imageUrl: EventEnv["imageUrl"]) =>
  event.images.map(image => imageUrl(image.media_type, image.data));

/** What a line of a transcript adds to the tool call it belongs to, when that one is among `items`. */
function attach(items: Item[], entry: AgentEvent, imageUrl: EventEnv["imageUrl"]) {
  if (!("id" in entry)) return;
  const tool = items.find(x => x.id === entry.id);
  if (!tool) return;
  if (entry.type === "patch") tool.hunks = entry.hunks;
  else if (entry.type === "tool_images") tool.imgs = toolImgs(entry, imageUrl);
  else if (entry.type === "tool_output") tool.output = entry.text;
  else if (entry.type === "sent_files")
    tool.sent = { files: entry.files, ...(entry.caption ? { caption: entry.caption } : {}) };
  else if (entry.type === "artifact") tool.artifact = entry.artifact;
}
/** A followed transcript is read in pieces: the results in this one of the tool calls `shown` from earlier ones. */
export function attachLate(shown: Item[], history: AgentEvent[], imageUrl: EventEnv["imageUrl"]) {
  for (const entry of history) {
    // only a command shows what it printed: the reader, without the call, could not tell whose output this is
    if (entry.type === "tool_output" && shown.find(x => x.id === entry.id)?.tool?.name !== "Bash") continue;
    attach(shown, entry, imageUrl);
  }
}

// ---------- history from the transcript, when a conversation opens for the first time
/** A transcript's events as items. `imageUrl` turns an inline image into something to show (a blob url). */
export function toItems(
  history: AgentEvent[],
  imageUrl: (mediaType: string, data: string) => string,
  t: Translate,
): Item[] {
  const items: Item[] = [];
  // the transcript's line times: a tool call starts at its line, and its result line (which gives no event of its
  // own) is the time before the next one. A user's message is a new prompt, not a result
  let at = 0;
  let line = 0;
  const settle = () => {
    const last = items[items.length - 1];
    if (line && last?.kind === "tool" && last.at) last.end = line;
  };
  for (const entry of history) {
    if (entry.type === "time") {
      settle();
      at = line = Date.parse(entry.at) || 0;
    } else if (entry.type === "user") {
      line = 0;
      // an image from the transcript as a thumbnail, or "" (a placeholder) when it is not inline
      const imgs = entry.images.map(image =>
        image && IMG_OK.includes(image.media_type) ? imageUrl(image.media_type, image.data) : "",
      );
      const { text, files } = splitFiles(entry.text);
      items.push({
        kind: "me",
        text,
        ...(at ? { at } : {}),
        ...(imgs.length ? { imgs } : {}),
        ...(files.length ? { files } : {}),
      });
    } else if (entry.type === "agent_message") items.push({ kind: "agent", text: entry.text, from: entry.from });
    else if (entry.type === "compacted") items.push({ kind: "compact", text: compactedText(entry, t), state: "ok" });
    else if (entry.type === "text") pushText(items, entry.text, entry.delta);
    else if (entry.type === "tool_call") items.push(toolItem(entry.id, entry.name, entry.input, "ok", at));
    else attach(items, entry, imageUrl);
  }
  settle();
  return items;
}

/** A transcript just read, with what the conversation got or changed while it was on its way (`since`, in order): a long
 *  one takes a minute on a phone. It holds everything up to a point: what came after that is added, and a tool call
 *  keeps its newer state. */
export function withLive(read: Item[], since: Item[]): Item[] {
  // what it holds of them is in its last lines; one followed from halfway a block has only the end of that block
  const tail = read.slice(-since.length);
  const holds = (item: Item) =>
    item.id
      ? read.some(x => x.id === item.id)
      : tail.some(
          x => x.kind === item.kind && (item.kind === "ai" ? x.text.endsWith(item.text) : x.text === item.text),
        );
  const newer = new Map(since.filter(item => item.id).map(item => [item.id, item]));
  return [
    ...read.map(item => (item.id && newer.get(item.id)) || item),
    ...since.slice(since.map(holds).lastIndexOf(true) + 1),
  ];
}

// whether a transcript has a message sent from here. It may carry more in front (mail text), and the same words may have
// been said before: one written well before this was sent is not it (the machine's clock may differ a little)
const wrote = (read: Item[], sent: Item) => {
  const text = sent.text.trim();
  return read.some(
    x =>
      x.kind === "me" &&
      (text ? x.text.trim().endsWith(text) : !x.text.trim()) &&
      (x.at ?? Infinity) > (sent.at ?? 0) - 60_000,
  );
};

/** What `shown` (the conversation when its transcript was asked for) ends on that the transcript does not have yet: the
 *  message just sent, or, while a turn runs (`busy`), the answer being streamed: its next piece would start in the middle. */
export function unwritten(read: Item[], shown: Item[], busy: boolean): Item[] {
  const last = shown[shown.length - 1];
  if (last?.kind === "me") return wrote(read, last) ? [] : [last];
  return busy && last?.kind === "ai" && !read.some(x => x.kind === "ai" && x.text.startsWith(last.text)) ? [last] : [];
}

/** The messages waiting for their pickup that a transcript just read has: the turn took them up unheard, so they show in
 *  the conversation only and that turn's end answers them too. */
export function settleWaiting(
  state: Pick<ConversationsState, "waiting" | "taken" | "status">,
  key: string,
  read: Item[],
) {
  const waiting = state.waiting[key] ?? [];
  const left = waiting.filter(item => !wrote(read, item));
  if (left.length === waiting.length) return;
  if (state.status[key] === "busy") state.taken[key] = (state.taken[key] || 0) + waiting.length - left.length;
  if (left.length) state.waiting[key] = left;
  else delete state.waiting[key];
}

/** How full the context was at the end of a transcript. */
export function contextOf(history: AgentEvent[], window?: number) {
  let context: ContextUse | undefined;
  for (const event of history) context = applyContext(context, event);
  if (!context) return context;
  // a transcript names no window: the one the conversation last reported, else more than the default can only be 1M
  return { ...context, window: window ?? (context.used > DEFAULT_WINDOW ? LARGE_WINDOW : context.window) };
}

/** history gives a "time" event before each transcript line's events: a user message is a new prompt, any later line
 *  moves the end. Kept for the "Klaar · duur" of a turn that ran outside the app. */
export function trackTimes(state: Pick<ConversationsState, "outsideAt">, key: string, rows: AgentEvent[]) {
  let at = 0;
  for (const row of rows) {
    if (row.type === "time") {
      at = Date.parse(row.at) || 0;
      if (at && state.outsideAt[key]) state.outsideAt[key].to = at;
    } else if (row.type === "user" && at) state.outsideAt[key] = { from: at, to: at };
  }
}

/** The turns the app's own processes have in flight after a reload (`running`: per key, 0 when idle but alive), for the
 *  conversations the page knows nothing about yet: a late poll never revives a turn that already ended. `owned`: the
 *  keys the backend runs, which the providers' session lists must not override; `adopted`: the ones now busy. */
export function adoptOwnedTurns(state: ConversationsState, running: Record<string, number>) {
  const owned = new Set<string>();
  const adopted: string[] = [];
  for (const [key, conversation] of Object.entries(state.chats)) {
    if (conversation.closed || !(key in running)) continue;
    owned.add(key);
    if (running[key] > 0 && state.status[key] === undefined) {
      state.status[key] = "busy";
      state.queued[key] = running[key];
      adopted.push(key);
    }
  }
  return { owned, adopted };
}
