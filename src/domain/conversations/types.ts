import type { PrepRun } from "../calendar/briefing.ts";
import type { Artifact, Hunk } from "../agents/types";

// The conversations: the app's own (with their messages, state and drafts), the terminal sessions next to them, and
// what is waiting for the user (permission cards, questions, background sessions that block).

// A conversation has its own key and hangs under a project (or under Algemeen when project is null).
// The key never changes, so moving a conversation to a project is only a label: the running
// process and its session are untouched. Metadata is kept locally, the session lives in the agent's CLI.
/** What a tool call carries, as far as the app reads it (the tool line, the permission card, the project guess). */
export type ToolInput = {
  file_path?: string;
  path?: string;
  content?: string;
  command?: string;
  pattern?: string;
  query?: string;
  url?: string;
  description?: string;
  subagent_type?: string;
  skill?: string;
  questions?: Question[];
  [other: string]: unknown;
};
/** A question an agent asks, with its options (AskUserQuestion). An option's `preview` is a mockup, code or ASCII
 *  sketch to compare the options by. */
export type Question = {
  question: string;
  multiSelect?: boolean;
  options?: { label: string; description?: string; preview?: string }[];
};
/** A session as the agent providers report it (`agents`): in the terminal or in the background. */
export type AgentSession = {
  id: string;
  sessionId: string;
  provider: string;
  kind: string; // "interactive" | "background"
  status: string; // "busy" | "idle"
  state?: string; // a background session: "blocked" | "done" | …
  name?: string;
  startedAt?: string;
  app?: boolean; // a process the app runs (under its broker), so never a terminal session
};
/** One line of a conversation. A tool line keeps the call, so it is drawn (and translated) when shown. */
export type Item = {
  kind: "me" | "ai" | "thinking" | "tool" | "err" | "note" | "done" | "compact" | "allowed" | "denied" | "agent";
  text: string;
  from?: string; // an agent's message: the agent that sent it
  id?: string;
  state?: "run" | "ok" | "err";
  path?: string;
  imgs?: string[];
  files?: string[]; // a user message's attached paths
  tool?: { name: string; input: ToolInput };
  /** a tool call: when it started and when its result came (ms), for the duration of a group of steps; a message of
   *  the user's: when it was sent; the end of a turn: when it ended; an allowed or denied line: when it was answered */
  at?: number;
  end?: number;
  /** the change a file tool made, with line numbers, when the provider reports it (Claude Code) */
  hunks?: Hunk[];
  /** what a command printed, when the provider reports it (Claude Code) */
  output?: string;
  /** a page the call published as a claude.ai Artifact (Claude Code): the step shows as its card */
  artifact?: Artifact;
  /** a SendUserFile call that delivered files (Claude Code): the step shows as those files */
  sent?: { files: string[]; caption?: string };
  /** the end of a turn: what the turn did, and what it cost when the provider says (USD) */
  receipt?: { edits: number; errors: number; agents: number; cost?: number };
  /** a turn refused because the agent is not signed in: drawn as a card with a sign-in button */
  login?: true;
};
/** A background task of the conversation as the list above the composer shows it: live only, never saved. `since`: when
 *  this page first saw it, `end`: when it ended (it stays a few seconds with its result). */
export type BgTask = {
  id: string;
  kind: string;
  agent?: string;
  description: string;
  run?: string; // Claude Code's run of it: a subagent resumed with SendMessage runs again under the same id
  since: number;
  status: "running" | "completed" | "failed" | "killed";
  end?: number;
  tools?: number;
  last?: string;
  summary?: string;
};
export type Chat = {
  key: string;
  project: string | null;
  vault?: string; // a general conversation's vault folder, picked before its first message: none for the main vault
  folder?: string; // the sidebar folder it sits in under its project (domain/navigation/sidebar-folders)
  title: string;
  at: number;
  draft?: boolean;
  fork?: string;
  closed?: number;
  mail?: string; // what goes in front of the first message: a mail or a card to read
  provider?: string; // its agent, set at the first message
  fromMail?: boolean; /* about a mail or has read mail */
  told?: string; // the project the agent was last told this conversation is about
  ask?: string[]; // the projects a Cmd-K question named: offered once, after it started
  orch?: true; // a worker the orchestrator started
  meeting?: string; // the meeting (Meeting.id) this conversation prepared
  prep?: PrepRun; // what of the old briefing a prep keeps (its points, ticked steps), until it has been merged back
  pr?: string; // the PR (its url) this conversation reviews, listed in that PR's detail
  answers?: string; // a second opinion: the review conversation it answers
  continues?: string; // the conversation this one goes on from, on another agent
  handoff?: true; // that one's history still goes in front of the first message
  window?: number; // the context window its last turn reported, for the meter once its transcript is read again
};
/** How the latest turn left a conversation, from the provider's own summary: one line, and what the user has to do ("" when nothing). */
export type Recap = { detail: string; needs: string };
/** How full a conversation's context is, in tokens. */
export type ContextUse = { used: number; window: number };
/** An image waiting to be sent: its media type, base64 data, and a blob url to show it. */
/** One question of a `/btw` aside and its answer (or the failure, `error`) once it came. Never part of the conversation. */
export type BtwPair = { id: string; question: string; answer?: string; error?: boolean };
export type Img = { mt: string; data: string; url: string };
/** A subagent a session spawned (Agent tool, background agents). */
export type Sub = {
  id: string;
  description: string;
  agentType?: string;
  model?: string;
  running: boolean;
  started_at: string;
  last_at: string;
  tool?: string;
  input?: ToolInput;
  text?: string;
  /** the context of its latest request, in tokens, and whether that answer stopped at the output limit (Claude Code) */
  ctx?: number;
  cut?: boolean;
};
/** A session open in the terminal (not started by the app), with the project snapshot.rs read from its transcript. */
export type TerminalSession = {
  key: string;
  sid: string;
  id: string;
  project: string | null;
  title: string;
  kind: string;
  status: string;
  state?: string;
  mtime: number;
};
/** A permission request or question waiting in pending/ (packages/agent-core PermissionRequest). */
export type Pending = {
  id: string;
  project: string;
  kind?: string;
  tool_name: string;
  tool_use_id?: string | null; // the tool call it is for, when the agent names it
  input: ToolInput;
  suggestions?: unknown[];
  at?: number; // when it was raised, seconds since the epoch
  provider?: string;
};
/** A transcript read from an offset: its events and where the next read starts. */
export type Transcript<E> = { items: E[]; next: number };
/** The app conversation key's provider and session id (app_sessions). */
export type SessionOf = Record<string, { provider: string; sid: string }>;
/** The answer a card gives: allow (once, or "always": the agent's own suggestions to remember it) or deny a permission, or a
 *  question's picked labels and typed "other" per question. */
export type CardChoice = "allow" | "always" | "deny" | { picked: string[][]; other: string[]; notes?: string[] };
export type RouteChoice = { key: string; text: string; hits: string[] };

/** A conversation refused for its provider's limit, waiting to be sent again: at the reset (`known`), or `at` is when
 *  the limits are read again. `fresh`: the refused turn did nothing yet, so its message goes again. */
export type Retry = { key: string; at: number; known: boolean; fresh: boolean };
export type RetryEvent =
  { type: "list"; retries: Retry[] } | { type: "fire"; key: string; fresh: boolean; switched?: boolean };
