// The agent contract on the webview side. The Rust side (src/lib.rs, pending.rs, usage.rs) is the source of
// these shapes; the backend sends them as JSON.
import type { Locales } from "./i18n";

/** What a provider can do; the app hides what is false. See `Caps` in src/lib.rs. */
export type Caps = {
  persistent: boolean; images: boolean; thinking: boolean; permissions: boolean; questions: boolean; subagents: boolean;
  fork: boolean; terminal: boolean; background: boolean; effort: boolean; limits: boolean; title: boolean; write: boolean; accounts: boolean; switches: boolean;
  liveModel: boolean; control: boolean; orch: boolean; picked: boolean; remote: boolean; mcp: boolean; bridge: boolean; plugins: boolean;
  skills: boolean; reload: boolean; aside: boolean; jobs: boolean; files: boolean; fence: "none" | "own" | "app";
};
export type Choice = { id: string; label: string };
export type Detect = { installed: boolean; bin: string; version?: string | null; loggedIn?: boolean | null; note?: string | null };
/** One provider as `agents_status` reports it: switched on in the settings, detected, its picks. */
export type AgentStatus = { id: string; name: string; on: boolean; caps: Caps; detect: Detect; models: Choice[]; efforts: Choice[]; bin: string; defaultBin: string;
  /** Slash commands (without the slash) that take no attachments. */ textOnly: string[] };

export type Image = { media_type: string; data: string };
/** One hunk of a file change: its start in the old and new file, its lines prefixed " ", "-" or "+". */
export type Hunk = { oldStart: number; newStart: number; lines: string[] };
/** A page the agent published as a claude.ai Artifact (Claude Code's `Artifact` tool). `path`: the local file it was
 *  published from, `root`: the folder its other files came from, `version`: its number on claude.ai, `updated`: it
 *  replaced an earlier version, `fromType`: the Artifact type it was made from (a design, slides, a dashboard). */
export type Artifact = { url: string; title?: string | null; icon?: string | null; path?: string | null; root?: string | null;
  version?: number | null; updated?: boolean; fromType?: string | null; open?: boolean };
export type TurnUsage = { input: number; output: number; cacheRead: number; cacheWrite: number; cost?: number | null };
/** A permission request or question in the pending folder (pending/<id>.json). */
export type PermissionRequest = { id: string; project: string; provider?: string; kind?: "tool" | "question" | ""; tool_name: string; input: any; tool_use_id?: string; request_id?: string; suggestions?: any[]; relay?: boolean; at: number };
/** The answer the app writes (pending/<id>.answer.json). A question: allow with `updatedInput.answers`. */
export type Decision = { behavior: "allow"; updatedInput: any; updatedPermissions?: any[] } | { behavior: "deny"; message: string };

/** A background task of Claude Code: `kind` is `local_bash`, `local_agent`, ..; `agent` the subagent's type. */
export type BackgroundTask = { id: string; kind: string; agent?: string | null; description: string; run?: string };

/** The normalised events, the Tauri event `agent` as `{project, provider, event}`, and history items. */
export type AgentEvent =
  | { type: "working" }
  | { type: "session"; id: string }
  | { type: "user"; text: string; images: (Image | null)[] }
  | { type: "picked"; text: string } // live, `caps.picked`: the agent took up a message sent to it
  | { type: "agent_message"; from: string; text: string } // another agent's message to this conversation (Claude Code)
  | { type: "text"; text: string; delta: boolean }
  | { type: "thinking"; text: string; delta: boolean }
  | { type: "tool_call"; id: string; name: string; input: any }
  | { type: "tool_result"; id: string; error: boolean }
  | { type: "patch"; id: string; hunks: Hunk[] } // the change a file tool made, when the provider reports it
  | { type: "tool_images"; id: string; images: Image[] } // the images a tool returned (a Read of a picture, a screenshot)
  | { type: "tool_output"; id: string; text: string } // what a command printed, whole (Bash only)
  | { type: "artifact"; id: string; artifact: Artifact } // a page the agent published as a claude.ai Artifact (Claude Code)
  | { type: "sent_files"; id: string; files: string[]; caption?: string | null } // the files the agent handed to the user (Claude Code's SendUserFile): absolute paths
  | { type: "permission"; request: PermissionRequest }
  | { type: "turn_end"; ok: boolean; error?: string | null; usage?: TurnUsage | null; duration_ms?: number | null }
  | { type: "time"; at: string }       // history only: when the transcript line after it was written
  | { type: "error"; text: string }
  | { type: "reset" }                 // the conversation started over (/clear); a new session follows
  | { type: "woke" }                // Claude Code started the turn that ends next itself: an artifact comment or a finished background task
  | { type: "compacting" }           // Claude Code is summarising the conversation to free context; `compacted` ends it
  | { type: "compacted"; trigger?: string | null; pre_tokens?: number | null; post_tokens?: number | null } // trigger: "manual" | "auto"
  | { type: "turn_summary"; category: string; detail: string; needs_action: string } // Claude Code's one-line status after a turn; needs_action is "" unless the user has to act
  | { type: "context"; used?: number | null; window?: number | null } // how full the context is: tokens in use and/or the model's window (Claude Code)
  | { type: "suggestion"; text: string } // live, Claude Code only: the message the user will probably send next
  | { type: "resolved"; model: string; effort?: string | null; default_model: boolean; default_effort: boolean } // what the CLI runs on; default_* when the conversation left it to the CLI
  | { type: "tasks"; tasks: BackgroundTask[] } // Claude Code's background tasks after a change: the whole set, it replaces what was shown
  | { type: "task_progress"; id: string; tool_uses?: number | null; tokens?: number | null; last_tool?: string | null; summary?: string | null }
  | { type: "task_ended"; id: string; status: "completed" | "failed" | "killed" }
  | { type: "task_output"; id: string; text: string } // what a background task printed (or why it could not be read)
  | { type: "task_summary"; detail: string | null } // the live one-line phrase of what the agent does mid-turn; null clears it
  | { type: "remote"; on: boolean; url?: string | null; state?: string | null } // Remote Control (Claude Code): on with the session's url, its bridge `state` alone, or off (with `state` the reason it did not turn on)
  | { type: "said"; text: string }   // added by the app: a message typed elsewhere (the phone, with Remote Control) that the agent took up
  | { type: "stderr"; text: string }   // added by the app: the process's stderr
  | { type: "side_answer"; id: string; text: string; error: boolean } // the answer to a side question (/btw), or why there is none
  | { type: "draft_saved"; folder: string; to: string[]; cc?: string[]; bcc?: string[] } // added by the app: a relay-mail draft (Claude Code only)
  | { type: "mail_read" } // added by the app: mail text enters the conversation, also through a subagent
  | { type: "reload"; busy: boolean } // added by the app: the answer to a reload of skills and plugins (Claude Code); busy: refused, a turn runs
  | { type: "commands"; commands: { name: string; description: string; argumentHint?: string }[] } // added by the app: Claude Code's slash commands and skills
  // added by the app: frames replayed from while the app was away ended, the transcript has what they said. `busy`
  // (the phone, after a connection that went): whether the server still runs a turn there; false ends one shown as
  // running whose end was lost with the old connection
  | { type: "resync"; busy?: boolean | null }
  | { type: "exit" };                  // added by the app: the process ended

/** A limit window; `label` is a key in the provider's strings, `name` fills its {name}. */
export type LimitWindow = { id: string; label: string; name?: string | null; pct: number; resets: string | null };
/** `reason` is a key `off.<reason>` in the provider's strings. */
export type Limits = { ok: true; plan?: string | null; windows: LimitWindow[] } | { ok: false; reason: string };
export type Tally = { input: number; output: number; cacheRead: number; cacheWrite: number; total: number; cost: number; unpriced: number };
export type Tokens = { today: Tally; week: Tally; vaultToday: Tally; vaultWeek: Tally;
  models: { model: string; today: Tally; week: Tally }[]; sessions: { sid: string; key?: string; today: Tally; week: Tally; last: number }[] };

/** The webview half of a provider: a default export of packages/agent-<id>/src/index.ts, registered in
 * src/agents/index.ts. Everything that runs is on the Rust side; this is how the app shows it. */
export interface AgentProvider<K extends string = string> {
  id: string;
  name: string;
  /** 16×16 SVG body. */
  glyph: string;
  /** Its UI strings in en/nl/fr/de. Keys the app looks up: `limits.loading`, `off.<reason>`, the `label` of each
   * limit window, `tokens.reading` and `set.help` (the settings pane's hint). */
  strings: Locales<K>;
  /** A model id as the usage view names it. */
  modelName?(id: string): string;
  /** Extra settings for Settings › Agents, stored next to `on` and `bin` in `settings.agents.providers.<id>` and
   * given to the backend as `env.opts`. `label` and each choice's `label` are keys in `strings`; the first choice
   * is the default. */
  options?: AgentOption<K>[];
  /** `caps.accounts`: its own config folder, the variable that names another one and the command that signs in there. */
  login?: { own: string; env: string; command: string };
}
export type AgentOption<K extends string = string> = { id: string; label: K; choices: { id: string; label: K }[] };
