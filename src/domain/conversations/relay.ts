import type { Snapshot } from "../workspace/types";
import { isCoordKey, isOrchKey } from "../orchestrator/rules.ts";
import { chatVault, isWaiting, label, needsYou } from "./rules.ts";
import type { ConversationsState, Translate } from "./state";
import type { Chat, Item } from "./types";

// What an agent gets of the user's conversations through the `relay` command (commands/window.json): plain data, only
// of the workspace it runs in, and nothing of a conversation about a mail beyond that it is there.

/** A `relay` command the backend passes to this window: the conversation that asks, the vault that one runs in ("" the
 *  main one, from the backend's own record) and the arguments, strings from the command line. */
export type RelayCall = {
  id: number;
  from: string;
  vault: string;
  action: string;
  args: Record<string, unknown>;
  mail: boolean; // the one that asks holds mail text: what it starts or writes to does too, then
  check: boolean; // nothing is done yet: the answer is what the user's card shows
  shown?: Record<string, unknown> | null; // what the card showed that the user said yes to
};
/** `mail`: the result holds text of a conversation that read mail, so the one that asked counts as one too. */
export type RelayAnswer = { result: unknown; mail?: boolean };

type S = Pick<ConversationsState, "chats" | "messages" | "status" | "pendingList" | "recap" | "outside">;
type Snap = Pick<Snapshot, "projects" | "vault">;

const iso = (ms: number) => new Date(ms).toISOString();
/** An argument as text, "" when it is left out. */
export const said = (value: unknown) =>
  typeof value === "string" || typeof value === "number" ? String(value).trim() : "";
/** A number argument in its range; `fallback` when it is left out. */
export function limitOf(value: unknown, max: number, fallback: number) {
  if (!said(value)) return fallback;
  const limit = Number(said(value));
  if (!Number.isInteger(limit) || limit < 1 || limit > max) throw new Error(`limit is a number from 1 to ${max}`);
  return limit;
}

export type RelayState = "waiting" | "working" | "needs_you" | "idle";
export function stateOf(s: S, key: string): RelayState {
  if (isWaiting(s, key)) return "waiting";
  if (s.status[key] === "busy" || s.outside[key] !== undefined) return "working";
  return needsYou(s, key) ? "needs_you" : "idle";
}

/** The folder of the workspace a call comes from: "" is the main one. */
export const workspaceFolder = (vault: string, snap: Pick<Snap, "vault">) => vault || (snap.vault?.vault ?? "");
/** Whether a conversation in `vault` may see this one: it runs in the same workspace and is no coordinator's. */
const visible = (chat: Chat, vault: string, snap: Snap) =>
  !isCoordKey(chat.key) && chatVault(chat, snap) === workspaceFolder(vault, snap);
/** The workspace's project by its key or the name it shows by. */
const projectNamed = (name: string, vault: string, snap: Snap) =>
  snap.projects.find(
    p =>
      (p.name === name || p.label === name) && (p.vault || workspaceFolder("", snap)) === workspaceFolder(vault, snap),
  );

const row = (s: S, snap: Snap, chat: Chat, t: Translate) => ({
  key: chat.key,
  title: chat.fromMail ? null : label(s, chat.key, t),
  ...(chat.fromMail && { mail: true }),
  project: snap.projects.find(p => p.name === chat.project)?.label ?? chat.project,
  agent: chat.provider ?? null,
  state: stateOf(s, chat.key),
  last_active: iso(chat.at),
  ...(chat.closed && { archived: iso(chat.closed) }),
});

export function listChats(s: S, snap: Snap, call: Pick<RelayCall, "from" | "vault" | "args">, t: Translate) {
  const { args } = call;
  const [project, query] = [said(args.project), said(args.query).toLowerCase()];
  const archived = ["yes", "true", "1"].includes(said(args.archived).toLowerCase()) || args.archived === true;
  const limit = limitOf(args.limit, 100, 30);
  const wanted = projectFor(snap, call);
  return Object.values(s.chats)
    .filter(chat => !chat.draft && !!chat.closed === archived && visible(chat, call.vault, snap))
    .filter(chat => !project || chat.project === wanted)
    .map(chat => ({ ...row(s, snap, chat, t), ...(chat.key === call.from && { this: true }) }))
    .filter(chat => !query || !!chat.title?.toLowerCase().includes(query))
    .sort((newer, older) => older.last_active.localeCompare(newer.last_active))
    .slice(0, limit);
}

/** The conversations an agent's search looks in: the workspace's, open and archived, but none about a mail and not the
 *  one that asks, which holds what it searches for. */
export const searchable = (s: Pick<S, "chats">, snap: Snap, call: Pick<RelayCall, "from" | "vault" | "args">) => {
  const project = projectFor(snap, call);
  return Object.values(s.chats).filter(
    chat =>
      !chat.draft &&
      !chat.fromMail &&
      chat.key !== call.from &&
      visible(chat, call.vault, snap) &&
      (!said(call.args.project) || chat.project === project),
  );
};
/** The conversations among those in which the words were said, best first, with the line. */
export function foundChats(
  s: S,
  snap: Snap,
  call: Pick<RelayCall, "from" | "vault" | "args">,
  hits: { key: string; before: string; hit: string; after: string }[],
  t: Translate,
) {
  const chats = new Map(searchable(s, snap, call).map(chat => [chat.key, chat]));
  return hits
    .flatMap(({ key, before, hit, after }) => {
      const chat = chats.get(key);
      return chat ? [{ ...row(s, snap, chat, t), said: before + hit + after }] : [];
    })
    .slice(0, limitOf(call.args.limit, 50, 10));
}

/** The conversation `key` names, when the one that asks may see it. The same answer when it does not exist and when it
 *  is another workspace's. */
export function chatFor(s: Pick<S, "chats">, snap: Snap, call: Pick<RelayCall, "vault" | "args">): Chat {
  const key = said(call.args.key);
  const chat = Object.values(s.chats).find(c => c.key === key);
  if (!chat || chat.draft || !visible(chat, call.vault, snap))
    throw new Error(`no conversation '${key}' in this workspace: conversation.list has them`);
  return chat;
}

/** A text argument that must say something. */
export function textOf(args: RelayCall["args"], name: string) {
  const text = said(args[name]);
  if (!text) throw new Error(`${name} is empty`);
  return text;
}
/** The project a call names, by its key: null for "-" or, when it may be left out, none. */
export function projectFor(snap: Snap, call: Pick<RelayCall, "vault" | "args">): string | null {
  const name = said(call.args.project);
  if (!name || name === "-") return null;
  const project = projectNamed(name, call.vault, snap);
  if (!project) throw new Error(`no project '${name}' in this workspace`);
  return project.name;
}
/** The conversation a call changes. Never the orchestrator's workers: it runs them itself. `self`: it may be the one
 *  that asks, which can not send to, stop or archive itself. */
export function changing(s: S, snap: Snap, call: Pick<RelayCall, "from" | "vault" | "args">, self = false): Chat {
  const chat = chatFor(s, snap, call);
  if (isOrchKey(chat.key)) throw new Error("that is a worker of the orchestrator, which runs it itself");
  if (chat.key === call.from && !self) throw new Error("that is this conversation itself");
  return chat;
}
/** Mail text for an agent that may not hold it (mail_allowed in actions.rs). */
export const NO_MAIL = "this conversation read mail, which only a Claude Code or Codex conversation may hold";
/** Why a message cannot go to a conversation now, null when it can. `mail`: the one that sends holds mail text,
 *  `mailAllowed`: the agent that gets it may hold that. */
export const cannotSend = (
  s: S & Pick<ConversationsState, "machines">,
  chat: Chat,
  mail: boolean,
  mailAllowed: boolean,
) =>
  chat.closed
    ? "it is archived: conversation.reopen first"
    : s.outside[chat.key] !== undefined
      ? "its turn still runs outside Relay, try again when it is idle"
      : mail && s.machines[chat.key]
        ? "this conversation read mail, which stays on this Mac, and that one runs on another machine"
        : mail && !mailAllowed
          ? NO_MAIL
          : null;

const LONG = 8000;
const cut = (text: string) => (text.length > LONG ? `${text.slice(0, LONG)}… (${text.length} characters)` : text);
/** What a tool call works on, in one line. */
export const toolLine = ({ tool }: Item) => {
  const on = [
    tool?.input?.description,
    tool?.input?.command,
    tool?.input?.file_path,
    tool?.input?.path,
    tool?.input?.pattern,
  ];
  return [tool?.name, on.find(value => typeof value === "string" && value)].filter(Boolean).join(": ").slice(0, 200);
};
const FROM: Partial<Record<Item["kind"], string>> = { me: "user", ai: "agent", err: "error" };

/** A conversation's last messages, oldest first. Its steps are left out, but for the one that runs now. */
export function readChat(s: S, snap: Snap, chat: Chat, args: RelayCall["args"], t: Translate) {
  const limit = limitOf(args.limit, 200, 20);
  const items = s.messages[chat.key] ?? [];
  const messages = items.filter(item => FROM[item.kind] && (item.text || item.files?.length));
  const state = stateOf(s, chat.key);
  const doing = state === "working" && items.filter(item => item.kind === "tool" && item.state === "run").pop();
  return {
    ...row(s, snap, chat, t),
    title: label(s, chat.key, t),
    ...(doing && { doing: toolLine(doing) }),
    earlier_messages: Math.max(0, messages.length - limit),
    messages: messages.slice(-limit).map(item => ({
      from: FROM[item.kind],
      text: cut(item.text),
      ...(item.files?.length && { files: item.files }),
      ...(item.kind === "me" && item.at && { at: iso(item.at) }),
    })),
  };
}

/** What waits for the user: the open cards and questions, and the turns that ended on something only they can do. */
export function waitingFor(s: S, snap: Snap, vault: string, t: Translate) {
  const about = (key: string) => {
    const mail = !!s.chats[key]?.fromMail;
    return { conversation: key, title: mail ? null : label(s, key, t), ...(mail && { mail: true }) };
  };
  const seen = (key: string) => !!s.chats[key] && !s.chats[key].closed && visible(s.chats[key], vault, snap);
  const cards = s.pendingList
    .filter(request => seen(request.project))
    .map(request => {
      const questions = request.input?.questions;
      const what = questions
        ? questions.map(q => q.question)
        : [toolLine({ kind: "tool", text: "", tool: { name: request.tool_name, input: request.input ?? {} } })];
      return {
        ...about(request.project),
        kind: questions ? "question" : "permission",
        ...(!s.chats[request.project].fromMail && { what }),
        ...(request.at && { since: iso(request.at * 1000) }),
      };
    });
  const turns = Object.keys(s.recap)
    .filter(key => seen(key) && stateOf(s, key) === "needs_you")
    .map(key => ({
      ...about(key),
      kind: "needs_you",
      ...(!s.chats[key].fromMail && { what: [s.recap[key].needs] }),
    }));
  return [...cards, ...turns];
}
