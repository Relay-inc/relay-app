// Every key the app builds from a string, in one place. Keys stay strings in the state (they go to localStorage and the
// backend), but nothing outside this module parses them: it asks `opened()` or `panelItem()` what a key is.

// ---------- what the middle column shows: a view, a provider's board, a terminal session, or an app conversation
export const VIEW = {
  wait: "__wait",
  reminders: "__rem",
  prs: "__prs",
  mail: "__mail",
  graph: "__brain", // the Brain view had it: a stored selection opens the Pages graph
  usage: "__usage",
  inbox: "__inbox", // the Pages tab's Inbox: notes dropped in without a place, filed from there
  collection: "__coll", // a collection of notes as a table or a board (the view itself is in the collections store)
  servers: "__servers",
  automations: "__auto", // the vault projects' automations: their schedules and runs
  pipelines: "__pipes", // every board pipeline: its state, its pause, its conversation
  archive: "__archive", // every closed conversation: search, reopen, delete // Organisations and servers: this Mac, the machines, the team servers (the item in the settings store)
} as const;
type ViewKey = (typeof VIEW)[keyof typeof VIEW];
const VIEWS: readonly string[] = Object.values(VIEW);
/** The one board before the providers: an old selection is read as Productive's board. */
export const LEGACY_BOARD = "__board";
const BOARD_PREFIX = "__board:";
const PLUGIN_PREFIX = "__plugin:";
const TERM_PREFIX = "t:";
const WORK_PREFIX = "work:";
const PAGE_PREFIX = "page:";
/** What Today has in progress, shown in the sidebar under its project (domain/today/work.ts). */
export type WorkKind = "review" | "mail" | "meeting";

/** A provider's board: `__board:<provider id>`. */
export const boardKey = (provider: string) => `${BOARD_PREFIX}${provider}`;
/** A plugin's view: `__plugin:<plugin id>`. */
export const pluginKey = (id: string) => `${PLUGIN_PREFIX}${id}`;
/** A session open in the terminal, not started by the app: `t:<session id>`. */
export const termKey = (sid: string) => `${TERM_PREFIX}${sid}`;
/** Work in progress on Today: `work:<kind>:<id>` (a review's item, a mail's key, a meeting's id). */
export const workKey = (kind: WorkKind, id: string) => `${WORK_PREFIX}${kind}:${id}`;
/** A workspace's note read as a page in the middle column: `page:<path>` (the main vault's relative, another's absolute). */
export const pageKey = (target: string) => `${PAGE_PREFIX}${target}`;
/** A new app conversation: `c:<time in base 36>`. Older ones are `general:<id>` or a project's name. */
export const newChatKey = (now: number) => `c:${now.toString(36)}`;
/** When an app conversation was made, from its key; 0 when the key does not say. */
export function chatTime(key: string) {
  const i = key.indexOf(":");
  return i < 0 ? 0 : parseInt(key.slice(i + 1), 36) || 0;
}
export const isLegacyGeneral = (key: string) => key.startsWith("general:");

type Opened =
  | { kind: "view"; view: ViewKey }
  | { kind: "board"; provider: string }
  | { kind: "plugin"; id: string }
  | { kind: "term"; sid: string }
  | { kind: "work"; work: WorkKind; id: string }
  | { kind: "page"; target: string }
  | { kind: "chat"; key: string };
/** What a selection key opens. */
export function opened(key: string): Opened {
  if (VIEWS.includes(key)) return { kind: "view", view: key as ViewKey };
  if (key.startsWith(BOARD_PREFIX)) return { kind: "board", provider: key.slice(BOARD_PREFIX.length) };
  if (key.startsWith(PLUGIN_PREFIX)) return { kind: "plugin", id: key.slice(PLUGIN_PREFIX.length) };
  if (key.startsWith(TERM_PREFIX)) return { kind: "term", sid: key.slice(TERM_PREFIX.length) };
  if (key.startsWith(PAGE_PREFIX)) return { kind: "page", target: key.slice(PAGE_PREFIX.length) };
  const work = /^work:(review|mail|meeting):(.+)$/.exec(key);
  if (work) return { kind: "work", work: work[1] as WorkKind, id: work[2] };
  return { kind: "chat", key };
}
export const isTerminal = (key: string) => key.startsWith(TERM_PREFIX);
/** The session id of a terminal key, "" for any other key. */
export const termSid = (key: string) => (isTerminal(key) ? key.slice(TERM_PREFIX.length) : "");

// ---------- what a detail shows: a PR or a mail next to its list, a tracker card in the ticket window
export type PanelItem =
  | { kind: "pr"; repo: string; number: number }
  | { kind: "mail"; account: string; id: string }
  | { kind: "card"; provider: string; id: string };
/** A PR: `owner/repo#12`. */
export const prKey = (repo: string, number: number | string) => `${repo}#${number}`;
/** A mail: `mail:<account>:<id>` (an email address has no colon, so the last one splits). */
export const mailKey = (m: { account: string; id: string }) => `mail:${m.account}:${m.id}`;
/** A card in a provider's tracker: `card:<provider>:<id>`. */
export const cardKey = (provider: string, id: string) => `card:${provider}:${id}`;

/** What a panel key shows; null for "" (the panel's tabs). */
export function panelItem(key: string): PanelItem | null {
  if (!key) return null;
  if (key.startsWith("mail:")) {
    const i = key.lastIndexOf(":");
    return { kind: "mail", account: key.slice("mail:".length, i), id: key.slice(i + 1) };
  }
  const card = /^card:([^:]+):(.+)$/.exec(key);
  if (card) return { kind: "card", provider: card[1], id: card[2] };
  const i = key.lastIndexOf("#");
  return { kind: "pr", repo: key.slice(0, i), number: Number(key.slice(i + 1)) };
}
export const isMailKey = (key: string) => panelItem(key)?.kind === "mail";
