// The orchestrator as the backend reports it (packages/relay-orch): its workers and the `orch` event.

/** What a worker reported when it ended its turn; `diff` is what Relay read from git itself, not the worker's word.
 *  `nothing`: it ran and there is nothing to report (only a worker whose destination is waiting or thread may say
 *  so); its worker is done, and nothing tells the user. */
export type OrchReport = {
  status: "done" | "blocked" | "failed" | "nothing";
  summary: string;
  questions: string | null;
  diff: string | null;
  flags: string[];
  /** for blocked: the answers the worker offers, as buttons */
  options?: string[];
  /** what Relay read from git per file: path, lines added, lines removed */
  files?: [string, number, number][];
};
/** silent: its turn ended without a report. */
export type WorkerState = "running" | "done" | "blocked" | "failed" | "stopped" | "silent";
export type Worker = {
  key: string; // its conversation key, "c:orch-w-<base36>"
  project: string | null; // the vault project it hangs under, null for Algemeen
  title: string;
  task: string;
  /** the work machine it runs on, null or absent for this Mac; its repo and worktree are then paths there */
  machine?: string | null;
  repo: string | null;
  worktree: string | null;
  branch: string | null;
  state: WorkerState;
  at: number; // started, ms
  ended: number | null;
  report: OrchReport | null;
  agent?: string; // the provider it runs on, "" for Claude Code
  model?: string;
  /** the user's answer to its blocked report, until its next report */
  answer?: string | null; // what dispatch asked for (fable, opus, sonnet, haiku), "" for the CLI default
  /** its own progress from its `step` tool, while it works: steps done of its plan, the one it is on */
  step?: { done: number; total: number; note: string | null } | null;
  /** its `decision` trail over its whole life, oldest first: what it chose, why, a pointer to the evidence, the result */
  decisions?: { at: number; decision: string; why: string; evidence: string | null; result: string | null }[];
  /** a board pipeline's worker: its ticket (domain/pipeline Ticket), the branch its PR goes to, the PR or why there is
   *  none, and what the pipeline last did on the board for it */
  ticket?: unknown;
  base_branch?: string | null;
  pr?: string | null;
  pr_error?: string | null;
  board?: string | null;
  /** up to when the comments on its PR were read (ms), null until some went to it, or 0: then its end counts */
  pr_read?: number | null;
  /** while Relay validates a pipeline worker's done: "checks" or "review" (it still counts as running) */
  phase?: string | null;
  rounds?: number;
  review_notes?: string | null;
  /** why a running worker looks stuck (a card nobody answered, no output for a long while), from the backend */
  stalled?: string | null;
  /** a pipeline worker's repos, each in its own worktree on `branch`, with its PR or why it has none; `repo`,
   *  `worktree` and `pr` are the first one's. Absent or empty for others and for pipeline workers from before */
  trees?: WorkerTree[];
  /** who asked for the run and where its end goes (orch.rs Origin, Destination). Absent on a worker from before
   *  them: see destinationOf in rules.ts, which derives it as the backend does */
  origin?: Origin | null;
  destination?: Destination | null;
};
/** Who a run is for: the user through the coordinator, a board ticket, a mention in a thread, an automation. */
export type OriginKind = "you" | "ticket" | "thread" | "schedule";
/** Where a run came from; `ref` is what the code that answers back needs, opaque to everyone else. */
export type Origin = { kind: OriginKind; ref: unknown };
/** A thread origin's ref from Slack (src-tauri slack.rs): the channel (its name, or a DM), the thread, who asked and
 *  whether that is the user (`me`), the link back, and whether a turn's end is posted there (`post`, default on).
 *  `parent`: the thread conversation that dispatched this worker. */
export type SlackRef = {
  source?: ThreadSource; // where the thread is, Slack when missing; GitHub: channel owner/repo, Linear: the team
  channel: string;
  channelName?: string | null;
  dm?: boolean;
  thread: string;
  user: string;
  name: string;
  me: boolean;
  link: string;
  post?: boolean;
  parent?: string;
};
export type ThreadSource = "slack" | "github" | "linear";
/** Where the end of a worker's turn goes: a turn in the coordinator, the board pipeline, a reply in its thread, or
 *  only its own record, listed under Waiting for you when it needs the user. */
export type Destination = "coordinator" | "ticket" | "thread" | "waiting";
/** One repo of a pipeline worker (orch.rs Tree). */
export type WorkerTree = {
  repo: string;
  worktree: string;
  start: string;
  base: string;
  checks: string;
  pr: string | null;
  pr_error: string | null;
};
/** The backend's `orch` event: a worker made or changed, or a user turn Relay wrote into a conversation itself. */
export type OrchEvent = { type: "worker"; worker: Worker } | { type: "sent"; key: string; text: string };
