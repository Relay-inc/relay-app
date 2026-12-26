import type { Chat, Item } from "../conversations/types";
import type { Destination, SlackRef, ThreadSource, Worker } from "./types";

// The orchestrator: one permanent coordinating conversation (`ORCH`) that starts worker conversations in vault projects
// through its own tools (src-tauri). Each worker is a normal conversation under its project, its report comes back into
// the coordinator as a user turn Relay writes itself.

/** The coordinator's conversation key: one, permanent. */
export const ORCH = "c:orch";
const WORKER_PREFIX = "c:orch-w-";
// a board pipeline's own coordinator: one per vault project with a pipeline (orch.rs pipe_key)
const PIPE_PREFIX = "c:orch:";
/** The conversation of a project's board pipeline. */
export const pipeKey = (project: string) => `${PIPE_PREFIX}${project}`;
/** The vault project of a pipeline's conversation, null for any other key. */
export const pipeProject = (key: string) => (key.startsWith(PIPE_PREFIX) && key.slice(PIPE_PREFIX.length)) || null;
/** The coordinator or a pipeline's conversation: permanent, never closed or retitled. */
export const isCoordKey = (key: string) => key === ORCH || !!pipeProject(key);
/** What Relay puts in front of a turn it writes itself: a worker's brief, a report into the coordinator. */
export const RELAY_PREFIX = "[Relay] ";

/** A coordinator or one of its workers: in this version they only run on this Mac. */
export const isOrchKey = (key: string) => isCoordKey(key) || key.startsWith(WORKER_PREFIX);
/** A turn Relay wrote, not the user: shown as its own block, live and from the transcript. */
export const isRelayTurn = (text: string) => text.startsWith(RELAY_PREFIX);
export const relayText = (text: string) => (isRelayTurn(text) ? text.slice(RELAY_PREFIX.length) : text);
// a Slack (GitHub, Linear) message Relay writes into its thread's conversation (orch.rs slack_turn): the asker on the
// first line, the text in an untrusted <slack> (<github>, <linear>) block, whose closing tag inside it is written <\/slack
const SLACK_TURN = /^\[Relay\] (Slack|GitHub|Linear) · (.+)\n\n<(slack|github|linear)>\n([\s\S]*?)\n<\/\3>/;
/** A thread's message in its conversation: where, who wrote it and what, shown as theirs. Null for any other turn. */
export function slackTurn(text: string) {
  const match = SLACK_TURN.exec(text);
  if (!match || match[1].toLowerCase() !== match[3]) return null;
  const source = match[3] as ThreadSource;
  return { source, name: match[2], text: match[4].replace(new RegExp(`<\\\\/${source}`, "gi"), `</${source}`) };
}
/** Who asked a worker's run in Slack and where, null when it did not come from a Slack thread. */
export function slackAsk(worker: Worker | undefined): SlackRef | null {
  if (worker?.origin?.kind !== "thread") return null;
  const ref = worker.origin.ref as SlackRef | null;
  return ref && typeof ref.name === "string" && typeof ref.link === "string" ? ref : null;
}
/** Whether the last user turn of a conversation is this text already (a transcript read just before the event). */
export const lastTurnIs = (items: Item[] | undefined, text: string) =>
  [...(items || [])].reverse().find(item => item.kind === "me")?.text === text;

/** The board: newest first, without the workers whose conversation was closed (reopening it brings the worker back). */
export const boardOrder = (workers: Iterable<Worker>, chats: Record<string, Chat> = {}) =>
  [...workers].filter(worker => !chats[worker.key]?.closed).sort((newer, older) => older.at - newer.at);
/** A worker's crab (ui/features/orchestrator/Crab): a board pipeline's worker is the engineer, else its model's. */
export type Costume = "fable" | "opus" | "sonnet" | "haiku" | "pipeline" | "plain";
export const costumeOf = (model: string | undefined, pipeline: boolean): Costume => {
  if (pipeline) return "pipeline";
  const name = (model ?? "").toLowerCase();
  return (["fable", "opus", "sonnet", "haiku"] as const).find(family => name.includes(family)) ?? "plain";
};
const NAMES = [
  "Pinchy",
  "Sheldon",
  "Snappy",
  "Bubbles",
  "Coral",
  "Barnacle",
  "Kelp",
  "Scuttle",
  "Nipper",
  "Krill",
  "Shelly",
  "Pebble",
  "Sandy",
  "Marina",
  "Gill",
  "Finn",
  "Pearl",
  "Wade",
  "Reef",
  "Tide",
  "Crusty",
  "Hermie",
  "Bisque",
  "Paddle",
  "Dune",
  "Moss",
  "Skipper",
  "Rocky",
  "Salty",
  "Squirt",
  "Mussel",
  "Cove",
  "Drift",
  "Ripple",
  "Pip",
  "Sprocket",
  "Clem",
  "Nemo",
  "Brine",
  "Wavelet",
  "Limpet",
  "Urchin",
  "Captain",
  "Dory",
  "Spindle",
  "Taffy",
  "Pickles",
  "Bramble",
];
/** A worker's name, picked by its key (its random part), so it is the same everywhere and after a restart. */
export function workerName(key: string) {
  let hash = 2166136261; // FNV-1a
  for (let i = 0; i < key.length; i++) hash = Math.imul(hash ^ key.charCodeAt(i), 16777619);
  return NAMES[(hash >>> 0) % NAMES.length];
}
/** What a worker waits on the user for: the question of its blocked or done report (until answered), or a turn that
 *  ended without a report (ask for it, or start it again). */
export type Need = { kind: "ask"; question: string; options: string[] } | { kind: "silent" };
export function needOf(worker: Worker): Need | null {
  if (worker.state === "silent") return { kind: "silent" };
  if (worker.report?.status === "nothing") return null;
  const question = worker.report?.questions?.trim();
  if ((worker.state !== "blocked" && worker.state !== "done") || worker.answer || !question) return null;
  return { kind: "ask", question, options: worker.report?.options ?? [] };
}
/** Where the end of a worker's turn goes: as the backend set it, else as a worker from before destinations ran
 *  (orch.rs Worker::destination): a ticket's worker to the board pipeline, any other to the coordinator. */
export const destinationOf = (worker: Worker): Destination =>
  worker.destination ?? (worker.ticket ? "ticket" : "coordinator");
/** A worker whose end is kept for Waiting for you and that needs the user there: it is blocked, it failed, or its turn
 *  ended without a report; a kept run (an automation's) also when it found something (done, not `nothing`). A
 *  thread's worker counts too (its blocked or failed report also went to the thread); the coordinator's and the
 *  pipeline's workers are shown where they report. */
export function waitsForYou(worker: Worker) {
  const destination = destinationOf(worker);
  if (destination === "waiting" && worker.state === "done") return worker.report?.status === "done";
  const kept = destination === "waiting" || destination === "thread";
  return kept && (worker.state === "blocked" || worker.state === "failed" || worker.state === "silent");
}
/** The title bar's summary: what runs, what waits on the user, what is done. */
export function boardCounts(workers: Worker[]) {
  return {
    running: workers.filter(worker => worker.state === "running").length,
    need: workers.filter(worker => needOf(worker)).length,
    done: workers.filter(worker => worker.state === "done").length,
  };
}
// ponytail: a run is a burst of dispatches (each worker started within RUN_GAP of the one after it), not the
// coordinator turn that started them; mark workers with their turn in the backend if bursts start to merge
const RUN_GAP = 20 * 60_000;
/** The workers list: the latest run (newest first, and when it started) and the earlier workers. */
export function splitRuns(workers: Iterable<Worker>) {
  const sorted = boardOrder(workers);
  let n = sorted.length ? 1 : 0;
  while (n < sorted.length && sorted[n - 1].at - sorted[n].at <= RUN_GAP) n++;
  return { run: sorted.slice(0, n), since: sorted[n - 1]?.at ?? 0, earlier: sorted.slice(n) };
}
/** The worker a report Relay wrote into the coordinator is from ("Report from worker c:orch-w-…"). */
export const reportKey = (text: string) => /Report from worker (c:orch-w-[a-z0-9]+)/.exec(text)?.[1] ?? null;
export const runningCount = (workers: Iterable<Worker>) =>
  [...workers].filter(worker => worker.state === "running").length;

/** The agent a new coordinator starts on: the one picked in its empty conversation, else the default, each only when it
 *  is on and runs the orchestrator's tools; else Claude Code (orch.rs coord_agent starts the same one). */
export const coordinatorAgent = (
  picked: string | undefined,
  standard: string,
  on: { id: string; caps: { orch: boolean } }[],
) => [picked, standard].find(id => on.some(agent => agent.id === id && agent.caps.orch)) ?? "claude";

/** The coordinator's conversation as the sidebar and the composer need it, whatever an older entry said. `provider`: its
 *  session's agent; without a session it has none of its own and `coordinatorAgent` says. */
export function ensureCoordinator(chats: Record<string, Chat>, provider?: string) {
  const existing = chats[ORCH];
  chats[ORCH] = {
    ...existing,
    key: ORCH,
    project: null,
    title: "Orchestrator",
    at: existing?.at ?? 0,
    draft: false,
  };
  if (provider) chats[ORCH].provider = provider;
  else delete chats[ORCH].provider;
  delete chats[ORCH].closed;
}

/** A project's pipeline conversation, under that project, made when it is new. `provider`: the agent of its session, or
 *  the pipeline's before it has one. True when something changed. */
export function ensurePipeChat(chats: Record<string, Chat>, project: string, provider: string): boolean {
  const key = pipeKey(project);
  if (chats[key] && !chats[key].closed && chats[key].provider === provider) return false;
  chats[key] = {
    ...chats[key],
    key,
    project,
    title: "Pipeline",
    at: chats[key]?.at ?? 0,
    draft: false,
    provider,
  };
  delete chats[key].closed;
  return true;
}

/** Whether a conversation is a row of the sidebar's project list: not a pipeline's conversation (it has its own row
 *  on top of its project) and not a pipeline's worker (reached from links in that conversation, the workers view and
 *  search). */
export const listedInSidebar = (chat: Pick<Chat, "key">, workers: Record<string, Pick<Worker, "ticket">>) =>
  !pipeProject(chat.key) && !workers[chat.key]?.ticket;

/** A worker's conversation, made when it is new. One adopted from the backend's list before the app knew it was a worker
 *  gets the worker's project and title; a known worker keeps what the user changed. True when something changed. */
export function ensureWorkerChat(chats: Record<string, Chat>, worker: Worker): boolean {
  const existing = chats[worker.key];
  if (existing?.orch) return false;
  chats[worker.key] = {
    ...existing,
    key: worker.key,
    at: existing?.at ?? worker.at,
    project: worker.project,
    title: worker.title,
    draft: false,
    provider: worker.agent || "claude",
    orch: true,
  };
  return true;
}

/** Workers running at once when the settings name no number (packages/relay-orch MAX_DEFAULT). */
const MAX_WORKERS = 12;
/** A worker that counts against that number: it runs on this Mac. */
export const runsHere = (w: Pick<Worker, "state" | "machine">) => w.state === "running" && !w.machine;
/** How many more workers may start now: the backend refuses one past the limit. */
export const workersLeft = (workers: Pick<Worker, "state" | "machine">[], max = MAX_WORKERS) =>
  max - workers.filter(runsHere).length;
