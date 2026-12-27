import type { Key } from "../../shared/i18n";
import type { Caps, Decision } from "../agents/types";
import type { Settings } from "../settings/types";
import type { Project, SessionItem, Snapshot } from "../workspace/types";
import { findProjects } from "../workspace/rules.ts";
import { termKey } from "../navigation/keys.ts";
import { ORCH } from "../orchestrator/rules.ts";
import type { ConversationsState, DraftsState, Translate } from "./state";
import type { CardChoice, Chat, Item, Pending, Sub, TerminalSession } from "./types";

type S = Pick<ConversationsState, "chats" | "messages">;

export const NEW = "Nieuw gesprek";
// placeholder titles are stored as they always were (Dutch) and shown in the UI language
const PLACEHOLDER: Record<string, Key> = {
  [NEW]: "nav.newChat",
  Gesprek: "chat.untitled",
  "Algemeen gesprek": "chat.general",
};
/** The titles of conversations that never got one: the first message names them once it is read. */
export const UNTITLED = [NEW, "Gesprek", "Algemeen gesprek"];
export const displayTitle = (title: string, t: Translate) => (PLACEHOLDER[title] ? t(PLACEHOLDER[title]) : title);
export const projectOf = (s: Pick<S, "chats">, key: string) => s.chats[key]?.project ?? null;
export const label = (s: Pick<S, "chats">, key: string, t: Translate) => displayTitle(s.chats[key]?.title || key, t);
/** A project's open conversations (null: the general ones), newest first. The orchestrator's coordinator is never one
 *  of them: it has its own row on top of the sidebar. */
export const chatsOf = (s: Pick<S, "chats">, project: string | null) =>
  Object.values(s.chats)
    .filter(
      conversation =>
        conversation.project === project && !conversation.draft && !conversation.closed && conversation.key !== ORCH,
    )
    .sort((newer, older) => older.at - newer.at);
/** What is stored under `chats`: a draft only once something is typed in it. */
export const chatsToStore = (s: Pick<ConversationsState, "chats"> & Pick<DraftsState, "typed">) =>
  Object.fromEntries(Object.entries(s.chats).filter(([key, conversation]) => !conversation.draft || s.typed[key]));
/** The conversations another window stored, taken over this window's: a draft of its own nobody stored stays, an
 *  unchanged one keeps its object (only what changed redraws). */
export function followChats(mine: Record<string, Chat>, stored: Record<string, Chat>) {
  const next: Record<string, Chat> = {};
  for (const [key, chat] of Object.entries(mine)) if (chat.draft && !stored[key]) next[key] = chat;
  for (const [key, chat] of Object.entries(stored))
    next[key] = mine[key] && JSON.stringify(mine[key]) === JSON.stringify(chat) ? mine[key] : chat;
  return next;
}
export const newChatEntry = (key: string, project: string | null, now: number): Chat => ({
  key,
  project,
  title: NEW,
  at: now,
  draft: true,
});
/** The project a conversation without one seems to be about, from what was asked and the notes it touched. */
export function aboutProject(s: Pick<S, "messages">, key: string, projects: Project[]): string | null {
  const score: Record<string, number> = {};
  for (const item of s.messages[key] || []) {
    if (item.kind === "me") {
      for (const name of findProjects(projects, item.text)) score[name] = (score[name] || 0) + 1;
    }
    if (item.kind === "tool" && item.path) {
      const segments = item.path.split("/").map(segment => segment.replace(/\.md$/, ""));
      for (const project of projects) {
        // a note or folder named after the project, wherever the vault keeps it
        if (segments.includes(project.name)) score[project.name] = (score[project.name] || 0) + 2;
      }
    }
  }
  const ranked = Object.entries(score).sort((first, second) => second[1] - first[1]);
  const [best, runnerUp] = ranked;
  return best && (!runnerUp || best[1] >= 2 * runnerUp[1]) ? best[0] : null;
}

// ---------- terminal sessions (not started by the app)
const GENERIC = /^obsidian-context-management-\w+$/;
export function terminalSessions(
  s: Pick<ConversationsState, "agentsList" | "appSids" | "forked">,
  sessions: SessionItem[],
  overrides: Settings["overrides"],
  t: Translate,
  hiddenOnes = false,
): TerminalSession[] {
  const liveBySid = new Map(s.agentsList.map(agent => [agent.sessionId, agent]));
  return sessions.flatMap(session => {
    const sid = session.sessionId;
    const agent = liveBySid.get(sid);
    // only sessions the providers still run, that the app did not start (`app`: its process, before its id is known),
    // listed or hidden as asked
    if (!agent || agent.app || s.appSids.includes(sid) || s.forked.includes(sid) !== hiddenOnes) return [];
    if (agent.kind === "background" && agent.state === "done") return [];
    const override = overrides[sid];
    const named = agent.name && !GENERIC.test(agent.name);
    return [
      {
        key: termKey(sid),
        sid,
        id: agent.id,
        mtime: session.last_at ? Date.parse(session.last_at) : 0,
        project: override !== undefined ? override : session.project,
        kind: agent.kind,
        status: agent.status,
        state: agent.state,
        title: named ? agent.name! : (session.last_user || t("chat.terminal")).slice(0, 48),
      },
    ];
  });
}
// background terminal sessions that wait
export const blockedAgents = (s: Pick<ConversationsState, "agentsList" | "hidden">) =>
  s.agentsList.filter(
    agent => agent.kind === "background" && agent.state === "blocked" && !s.hidden.includes(agent.id),
  );
export const waitCount = (s: Pick<ConversationsState, "agentsList" | "hidden" | "pendingList">) =>
  s.pendingList.length + blockedAgents(s).length;
export const isWaiting = (s: Pick<ConversationsState, "pendingList">, key: string) =>
  s.pendingList.some(request => request.project === key);
/** A turn that ended on something only the user can do (a question, a choice): the provider's own summary says so. */
export const needsYou = (s: Pick<ConversationsState, "recap">, key: string) => !!s.recap[key]?.needs;
export const runningSubs = (s: Pick<ConversationsState, "subs">, key: string) =>
  (s.subs[key] || []).filter(sub => sub.running).length;
/** What was closed under a project (or under Algemeen when project is null), newest first. */
export function closedOf(
  s: Pick<ConversationsState, "chats">,
  hiddenTerminals: TerminalSession[],
  project: string | null,
  t: Translate,
): { key: string; title: string }[] {
  const closedChats = Object.values(s.chats)
    .filter(conversation => conversation.closed && conversation.project === project)
    .sort((newer, older) => older.closed! - newer.closed!)
    .map(conversation => ({ key: conversation.key, title: displayTitle(conversation.title, t) }));
  const closedTerminals = hiddenTerminals
    .filter(session => session.project === project)
    .map(session => ({ key: session.key, title: session.title }));
  return [...closedChats, ...closedTerminals].slice(0, 8);
}
/** The archive: every archived app conversation, newest first, whose title or project holds the query (case ignored)
 *  or that is in `said`, only those of `project` when one is given (null is Algemeen, undefined all). */
export function archived(
  s: Pick<ConversationsState, "chats">,
  query: string,
  t: Translate,
  project?: string | null,
  said: string[] = [],
) {
  const q = query.trim().toLowerCase();
  return Object.values(s.chats)
    .filter(conversation => conversation.closed && (project === undefined || conversation.project === project))
    .map(conversation => ({ ...conversation, title: displayTitle(conversation.title, t) }))
    .filter(
      conversation =>
        !q ||
        said.includes(conversation.key) ||
        `${conversation.title} ${conversation.project ?? ""}`.toLowerCase().includes(q),
    )
    .sort((newer, older) => older.closed! - newer.closed!);
}
export type ArchiveBucket = "today" | "week" | "earlier";
/** The Archive view's heading for a conversation archived at `closed`: today, in the six days before (local time), or
 *  earlier. */
export function archiveBucket(closed: number, now: number): ArchiveBucket {
  const midnight = new Date(now);
  midnight.setHours(0, 0, 0, 0);
  if (closed >= midnight.getTime()) return "today";
  const weekAgo = new Date(midnight);
  weekAgo.setDate(weekAgo.getDate() - 6);
  return closed >= weekAgo.getTime() ? "week" : "earlier";
}
/** A question with options (kind "question"; files from before the providers only have Claude's tool name). */
export const isQuestion = (request: Pending) => request.kind === "question" || request.tool_name === "AskUserQuestion";

/** Tokens in thousands: "42k". */
export const ktokens = (n: number) => `${Math.round(n / 1000)}k`;
/** A subagent's type, model and the context of its latest request: "Explore · haiku · 42k context". */
export const subMeta = (sub: Sub, t: Translate) =>
  [sub.agentType, sub.model, sub.ctx ? t("agents.ctx", { n: ktokens(sub.ctx) }) : ""].filter(Boolean).join(" · ");
export const formatDuration = (seconds: number) => {
  const total = Math.max(0, Math.round(seconds));
  return total < 60 ? `${total} s` : `${Math.floor(total / 60)} min ${total % 60} s`;
};
/** When the running turn started: with the user's last message, unless a turn ended after it (Claude started this one
 *  itself, then nothing). */
export const turnSince = (items: Item[] | undefined) => {
  const last = [...(items || [])].reverse().find(item => item.kind === "me" || item.kind === "done");
  return last?.kind === "me" ? last.at : undefined;
};
/** Seconds without output after which a running turn reads as quiet. */
export const QUIET_AFTER = 90;
/** How long a running turn has been silent, once that is QUIET_AFTER or more; 0 when nothing was heard yet. */
export const quietFor = (now: number, heardAt: number | undefined) => {
  if (!heardAt) return 0;
  const seconds = (now - heardAt) / 1000;
  return seconds >= QUIET_AFTER ? seconds : 0;
};
/** The last answer of a conversation, for a banner. */
export const lastAi = (items: Item[] | undefined, t: Translate) =>
  [...(items || [])].reverse().find(item => item.kind === "ai")?.text || t("work.done");

// ---------- permission and question cards
const SKIPPED_QUESTION =
  "The user skipped the question and will answer in the conversation instead. Wait for their message.";
// a question skipped is answered in the conversation itself
const denial = (request: Pending): Decision => ({
  behavior: "deny",
  message: isQuestion(request) ? SKIPPED_QUESTION : "Denied in the app.",
});
// the picked labels and the typed "other" per question; null when nothing is answered. Annotations, per question:
// the preview of the one option picked, and the note on the choice
function questionAnswers(
  request: Pending,
  choice: { picked: string[][]; other: string[]; notes?: string[] },
): Decision | null {
  const answers: Record<string, string> = {};
  const annotations: Record<string, { preview?: string; notes?: string }> = {};
  (request.input.questions || []).forEach((question, i) => {
    const labels = [...(choice.picked[i] || [])];
    const other = (choice.other[i] || "").trim();
    if (other) labels.push(other);
    if (!labels.length) return;
    answers[question.question] = labels.join(", ");
    const preview =
      choice.picked[i]?.length === 1
        ? question.options?.find(option => option.label === choice.picked[i][0])?.preview
        : undefined;
    const notes = (choice.notes?.[i] || "").trim();
    if (preview || notes) annotations[question.question] = { ...(preview && { preview }), ...(notes && { notes }) };
  });
  if (!Object.keys(answers).length) return null;
  return {
    behavior: "allow",
    updatedInput: { ...request.input, answers, ...(Object.keys(annotations).length && { annotations }) },
  };
}
/** What a card's answer tells the agent; null for a question with nothing answered. */
export function decisionOf(request: Pending, choice: CardChoice): Decision | null {
  if (choice === "allow") return { behavior: "allow", updatedInput: request.input };
  if (choice === "always")
    return { behavior: "allow", updatedInput: request.input, updatedPermissions: request.suggestions };
  if (choice === "deny") return denial(request);
  return questionAnswers(request, choice);
}

/** Whether a message sent during a turn waits below the conversation: only when the agent says it took the message up
 *  (`picked`), else it goes into the conversation at once. */
export const waitsForPickup = (caps: Pick<Caps, "picked"> | undefined) => !!caps?.picked;
/** Why a conversation cannot run on a work machine: its agent cannot, it started with a mail, or it is in a shared
 *  vault (a machine has the main vault's mirror only). */
export const machineBlock = (caps: Pick<Caps, "remote"> | undefined, fromMail: boolean, shared = false): Key | null =>
  !caps?.remote
    ? "composer.machineAgents"
    : fromMail
      ? "composer.machineNoMail"
      : shared
        ? "composer.machineSharedVault"
        : null;
/** Whether a conversation moved from project `from` to `to` (null: a general one, in `general`, the vault picked for it,
 *  else the main vault) changes vault. One with a session keeps running in the vault it started in (src-tauri
 *  `fence`), so it may not. A project the snapshot does not have is in an unknown vault: a move from or into it counts
 *  as a change. */
export function changesVault(
  snap: Pick<Snapshot, "projects" | "vault">,
  from: string | null,
  to: string | null,
  general?: string,
) {
  if (from === to) return false;
  const vaultOf = (name: string | null) => {
    if (!name) return general || snap.vault?.vault;
    const project = snap.projects.find(candidate => candidate.name === name);
    return project ? project.vault || snap.vault?.vault : null; // no `vault` from an older backend: the main one
  };
  const [a, b] = [vaultOf(from), vaultOf(to)];
  return a === null || b === null || a !== b;
}
/** The projects of a general conversation's vault (`general`, else the main one): the ones it may move to once it
 *  started, and the ones its first message is routed to. */
export const sameVaultProjects = (snap: Pick<Snapshot, "projects" | "vault">, general?: string) =>
  snap.projects.filter(project => !changesVault(snap, null, project.name, general));

/** A vault a conversation may run in: its folder, the name it shows by (a shared vault's own name, else its folder's)
 *  and whether it is the main vault. */
export type VaultChoice = { folder: string; name: string; main: boolean };
/** Every vault here, the main one first, then the folders the user added and the shared vaults (src-tauri
 *  `all_vaults`). */
export function vaultChoices(s: Pick<Settings, "vault" | "extraVaults" | "sharedVaults">): VaultChoice[] {
  const shared = s.sharedVaults ?? [];
  const folders = [...new Set([s.vault, ...(s.extraVaults ?? []), ...shared.map(v => v.folder)].filter(Boolean))];
  return folders.map(folder => ({
    folder,
    name: shared.find(v => v.folder === folder)?.name || folder.replace(/\/+$/, "").split("/").pop() || folder,
    main: folder === s.vault,
  }));
}
/** The workspace the sidebar shows and new conversations start in: the folder picked in the footer while it is still
 *  one of the vaults here, else the main vault. */
export function activeWorkspace(s: Pick<Settings, "vault" | "extraVaults" | "sharedVaults">, picked: string) {
  return picked && vaultChoices(s).some(choice => choice.folder === picked) ? picked : s.vault;
}
/** Whether something running in `vault` shows in the workspace `shown`: its own, or the main one when `vault` is no
 *  longer a workspace here (a folder removed), so nothing that ran there goes missing. */
export function inWorkspace(vault: string, shown: string, s: Pick<Settings, "vault" | "extraVaults" | "sharedVaults">) {
  return vault === shown || (shown === s.vault && !vaultChoices(s).some(choice => choice.folder === vault));
}
/** The vault folder a conversation runs in: its project's, else the one picked for it (a general one), else the main
 *  vault. */
export function chatVault(
  chat: Pick<Chat, "project" | "vault"> | undefined,
  snap: Pick<Snapshot, "projects" | "vault">,
) {
  const main = snap.vault?.vault ?? "";
  if (!chat?.project) return chat?.vault || main;
  return snap.projects.find(project => project.name === chat.project)?.vault || main;
}
/** The composer's vault pick for a conversation not started yet: the vaults offered (none when there is only one), the
 *  one it runs in, and whether that is fixed (a project's conversation runs in its project's vault, pick a general one
 *  for another) or another vault than the main one (it runs on this Mac, with Claude Code only). */
export function vaultPick(
  chat: Pick<Chat, "project" | "vault"> | undefined,
  s: Pick<Settings, "vault" | "extraVaults" | "sharedVaults">,
  snap: Pick<Snapshot, "projects" | "vault">,
) {
  const list = vaultChoices(s);
  const value = chatVault(chat, snap);
  return {
    list: list.length > 1 ? list : [],
    value,
    fixed: !!chat?.project,
    other: !!value && value !== snap.vault?.vault,
  };
}
/** What a pick in the composer stores on a general conversation: the folder, nothing for the main vault. */
export const pickedVault = (folder: string, main: string) => (folder && folder !== main ? folder : undefined);
/** Whether a conversation has a process in a vault already: its session, or a first message sent whose session id is
 *  not back yet (a turn running, a message queued or in its log). Such a conversation stays in that vault. */
export const hasStarted = (s: Pick<ConversationsState, "sidOf" | "status" | "queued" | "messages">, key: string) =>
  !!s.sidOf[key] ||
  s.status[key] === "busy" ||
  (s.queued[key] ?? 0) > 0 ||
  (s.messages[key] ?? []).some(item => item.kind === "me");

/** Whether a conversation can be shared with the phone: one that exists and is not about a mail, a terminal session,
 *  the orchestrator's or on another machine (the backend refuses those too). */
export const canPhoneShare = (
  chat: Pick<Chat, "fromMail"> | undefined,
  terminal: boolean,
  orch: boolean,
  machine: boolean,
) => !!chat && !chat.fromMail && !terminal && !orch && !machine;

type Suggestion = {
  type?: string;
  mode?: string;
  directories?: string[];
  rules?: { toolName: string; ruleContent?: string }[];
};
/** What "Always allow" stores, a line each: the rules, folders or mode the agent suggested. */
export const rulesOf = (request: Pick<Pending, "suggestions">) =>
  ((request.suggestions ?? []) as Suggestion[]).flatMap(s =>
    s.rules
      ? s.rules.map(rule => (rule.ruleContent ? `${rule.toolName}(${rule.ruleContent})` : rule.toolName))
      : (s.directories ?? [s.mode ?? s.type ?? ""]),
  );
