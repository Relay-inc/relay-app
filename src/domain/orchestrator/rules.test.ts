import { test } from "node:test";
import assert from "node:assert/strict";
import type { Chat } from "../conversations/types";
import type { Worker } from "./types";
import {
  ORCH,
  boardOrder,
  costumeOf,
  needOf,
  boardCounts,
  destinationOf,
  waitsForYou,
  slackTurn,
  slackAsk,
  splitRuns,
  reportKey,
  workerName,
  coordinatorAgent,
  ensureCoordinator,
  ensurePipeChat,
  ensureWorkerChat,
  isCoordKey,
  isOrchKey,
  listedInSidebar,
  pipeKey,
  pipeProject,
  isRelayTurn,
  lastTurnIs,
  relayText,
  runningCount,
  workersLeft,
} from "./rules.ts";

const worker = (key: string, extra: Partial<Worker> = {}): Worker => ({
  key,
  project: "Northwind Portal",
  title: `Worker ${key}`,
  task: "Prepare the price range",
  repo: null,
  worktree: null,
  branch: null,
  state: "running",
  at: 1000,
  ended: null,
  report: null,
  ...extra,
});

test("a new worker gets its conversation under its project", () => {
  const chats: Record<string, Chat> = {};
  assert.equal(ensureWorkerChat(chats, worker("c:orch-w-1")), true);
  assert.deepEqual(chats["c:orch-w-1"], {
    key: "c:orch-w-1",
    project: "Northwind Portal",
    title: "Worker c:orch-w-1",
    at: 1000,
    draft: false,
    provider: "claude",
    orch: true,
  });
  ensureWorkerChat(chats, worker("c:orch-w-2", { agent: "codex" }));
  assert.equal(chats["c:orch-w-2"].provider, "codex");
});

test("a known worker keeps what the user changed, one adopted as a plain chat becomes the worker", () => {
  const chats: Record<string, Chat> = {
    "c:orch-w-1": { key: "c:orch-w-1", project: "Harbor CRM", title: "Renamed", at: 5, orch: true },
    "c:orch-w-2": { key: "c:orch-w-2", project: null, title: "Gesprek", at: 7, told: "x" },
  };
  assert.equal(ensureWorkerChat(chats, worker("c:orch-w-1")), false);
  assert.equal(chats["c:orch-w-1"].title, "Renamed");
  assert.equal(ensureWorkerChat(chats, worker("c:orch-w-2", { project: null, title: "Brief" })), true);
  assert.equal(chats["c:orch-w-2"].title, "Brief");
  assert.equal(chats["c:orch-w-2"].orch, true);
  assert.equal(chats["c:orch-w-2"].at, 7);
  assert.equal(chats["c:orch-w-2"].told, "x");
});

test("the coordinator starts on the agent picked, else the default, never one without its tools", () => {
  const on = (...ids: string[]) => ids.map(id => ({ id, caps: { orch: id !== "pi" } }));
  assert.equal(coordinatorAgent("codex", "claude", on("claude", "codex")), "codex");
  assert.equal(coordinatorAgent(undefined, "codex", on("claude", "codex")), "codex");
  assert.equal(coordinatorAgent("codex", "claude", on("claude")), "claude", "switched off again");
  assert.equal(coordinatorAgent("claude", "codex", on("codex")), "codex");
  assert.equal(coordinatorAgent(undefined, "pi", on("pi", "codex")), "claude");
});

test("the coordinator is general, without an agent of its own, never a draft and never closed", () => {
  const chats: Record<string, Chat> = {
    [ORCH]: { key: ORCH, project: "Harbor CRM", title: "Gesprek", at: 3, closed: 9, provider: "claude" },
  };
  ensureCoordinator(chats);
  assert.deepEqual(chats[ORCH], {
    key: ORCH,
    project: null,
    title: "Orchestrator",
    at: 3,
    draft: false,
  });
  ensureCoordinator(chats, "codex");
  assert.equal(chats[ORCH].provider, "codex", "its session's agent");
  const empty: Record<string, Chat> = {};
  ensureCoordinator(empty);
  assert.equal(empty[ORCH].at, 0);
});

test("a pipeline's conversation: its own key per project, permanent, under its project", () => {
  const key = pipeKey("Acme Web");
  assert.equal(key, "c:orch:Acme Web");
  assert.equal(pipeProject(key), "Acme Web");
  assert.equal(pipeProject(ORCH), null);
  assert.equal(pipeProject("c:orch-w-abc"), null);
  assert.equal(pipeProject("c:orch:"), null);
  assert.ok(isOrchKey(key) && isCoordKey(key) && isCoordKey(ORCH) && !isCoordKey("c:orch-w-abc"));
  const chats: Record<string, Chat> = { [key]: { key, project: "Acme Web", title: "Pipeline", at: 5, closed: 9 } };
  assert.equal(ensurePipeChat(chats, "Acme Web", "claude"), true, "a closed one comes back");
  assert.deepEqual(chats[key], {
    key,
    project: "Acme Web",
    title: "Pipeline",
    at: 5,
    draft: false,
    provider: "claude",
  });
  assert.equal(ensurePipeChat(chats, "Acme Web", "claude"), false);
  assert.equal(ensurePipeChat(chats, "Acme Web", "codex"), true, "another agent since it started over");
  assert.equal(chats[key].provider, "codex");
  assert.equal(ensurePipeChat(chats, "Northwind", "claude"), true);
  assert.equal(chats[pipeKey("Northwind")].at, 0);
});

test("board: newest first, running counted", () => {
  const list = [
    worker("a", { at: 1 }),
    worker("b", { at: 3, state: "done" }),
    worker("c", { at: 2, state: "blocked" }),
  ];
  assert.deepEqual(
    boardOrder(list).map(w => w.key),
    ["b", "c", "a"],
  );
  assert.equal(list[0].key, "a"); // the input stays as it was
  assert.equal(runningCount(list), 1);
  assert.equal(runningCount([]), 0);
  // a worker whose conversation was closed leaves the board
  const chats = { b: { key: "b", project: null, title: "b", at: 3, closed: 5 } } as Record<string, Chat>;
  assert.deepEqual(
    boardOrder(list, chats).map(w => w.key),
    ["c", "a"],
  );
});

test("the orchestrator's keys", () => {
  assert.equal(isOrchKey(ORCH), true);
  assert.equal(isOrchKey("c:orch-w-k1"), true);
  assert.equal(isOrchKey("c:orchard"), false);
  assert.equal(isOrchKey("c:lq3x"), false);
});

test("turns Relay wrote itself", () => {
  assert.equal(isRelayTurn("[Relay] Report from worker c:orch-w-x (Harbor CRM): done"), true);
  assert.equal(isRelayTurn("[Relay]without a space"), false);
  assert.equal(isRelayTurn("Someone says [Relay] "), false);
  assert.equal(relayText("[Relay] Task"), "Task");
  assert.equal(relayText("plain"), "plain");
});

test("a turn the transcript already holds is not added twice", () => {
  const items = [
    { kind: "me" as const, text: "[Relay] Report" },
    { kind: "ai" as const, text: "Noted" },
  ];
  assert.equal(lastTurnIs(items, "[Relay] Report"), true);
  assert.equal(lastTurnIs(items, "[Relay] Another"), false);
  assert.equal(lastTurnIs(undefined, "x"), false);
});

test("crab: the pipeline's engineer, else the model's costume, else plain", () => {
  assert.equal(costumeOf("opus", true), "pipeline");
  assert.equal(costumeOf("sonnet", false), "sonnet");
  assert.equal(costumeOf("claude-haiku-5-5", false), "haiku");
  assert.equal(costumeOf("", false), "plain");
  assert.equal(costumeOf(undefined, false), "plain");
});

test("worker name: the same for a key, spread over the names", () => {
  assert.equal(workerName("c:orch-w-a1"), workerName("c:orch-w-a1"));
  const names = new Set(Array.from({ length: 200 }, (_, i) => workerName(`c:orch-w-${i.toString(36)}`)));
  assert.ok(names.size > 30);
});

test("need: a blocked or done question until answered, a silent end, nothing else", () => {
  const report = {
    status: "blocked",
    summary: "",
    questions: "Deploy tonight?",
    diff: null,
    flags: [],
    options: ["Yes", "No"],
  };
  assert.deepEqual(needOf(worker("a", { state: "blocked", report })), {
    kind: "ask",
    question: "Deploy tonight?",
    options: ["Yes", "No"],
  });
  assert.equal(needOf(worker("a", { state: "blocked", report, answer: "Yes" })), null);
  assert.equal(needOf(worker("a", { state: "blocked", report: { ...report, questions: null } })), null);
  assert.deepEqual(needOf(worker("a", { state: "silent" })), { kind: "silent" });
  assert.equal(needOf(worker("a", { state: "done", report }))?.kind, "ask");
  assert.equal(needOf(worker("a", { state: "failed", report })), null);
  assert.equal(
    needOf(worker("a", { state: "done", report: { ...report, status: "nothing" } })),
    null,
    "nothing asks nothing",
  );
  assert.deepEqual(boardCounts([worker("a"), worker("b", { state: "silent" }), worker("c", { state: "done" })]), {
    running: 1,
    need: 1,
    done: 1,
  });
});

test("runs: a burst of dispatches is this run, the rest earlier", () => {
  const MIN = 60_000;
  const list = [worker("a", { at: 100 * MIN }), worker("b", { at: 95 * MIN }), worker("c", { at: 10 * MIN })];
  const { run, since, earlier } = splitRuns(list);
  assert.deepEqual(
    run.map(w => w.key),
    ["a", "b"],
  );
  assert.equal(since, 95 * MIN);
  assert.deepEqual(
    earlier.map(w => w.key),
    ["c"],
  );
  assert.deepEqual(splitRuns([]), { run: [], since: 0, earlier: [] });
  assert.equal(reportKey('[Relay] Report from worker c:orch-w-b2 (Beacon, "x"): done'), "c:orch-w-b2");
  assert.equal(reportKey("Message from the coordinator"), null);
});

test("sidebar rows: no pipeline worker and not the pipeline's conversation, which has its own row", () => {
  const workers = {
    "c:orch-w-t1": worker("c:orch-w-t1", { ticket: { pipeline: "Acme Web", card: "1" } }),
    "c:orch-w-l1": worker("c:orch-w-l1"),
  };
  const shown = ["c:abc", "c:orch-w-t1", "c:orch-w-l1", pipeKey("Acme Web"), ORCH].filter(key =>
    listedInSidebar({ key }, workers),
  );
  assert.deepEqual(shown, ["c:abc", "c:orch-w-l1", ORCH]);
});

test("a worker from before destinations ends where it always did: a ticket's on the board, any other in the coordinator", () => {
  assert.equal(destinationOf(worker("a")), "coordinator");
  assert.equal(destinationOf(worker("a", { ticket: { number: "12" } })), "ticket");
  assert.equal(destinationOf(worker("a", { ticket: { number: "12" }, destination: "waiting" })), "waiting");
  assert.equal(destinationOf(worker("a", { destination: null })), "coordinator");
});

test("Waiting for you lists a kept run that is blocked, failed or silent, never one with nothing to report", () => {
  const kept = (extra: Partial<Worker>) => worker("a", { destination: "waiting", ...extra });
  const report = { status: "blocked" as const, summary: "s", questions: "Which?", diff: null, flags: [] };
  assert.equal(waitsForYou(kept({ state: "blocked", report })), true);
  assert.equal(waitsForYou(kept({ state: "failed", report: { ...report, status: "failed" } })), true);
  assert.equal(waitsForYou(kept({ state: "silent" })), true);
  assert.equal(waitsForYou(kept({ state: "done", report: { ...report, status: "nothing", questions: null } })), false);
  assert.equal(waitsForYou(kept({ state: "done", report: { ...report, status: "done" } })), true, "found something");
  assert.equal(
    waitsForYou(worker("a", { destination: "thread", state: "done", report: { ...report, status: "done" } })),
    false,
  );
  assert.equal(waitsForYou(kept({ state: "running" })), false);
  assert.equal(
    waitsForYou(worker("a", { destination: "thread", state: "failed" })),
    true,
    "until #711 replies in the thread",
  );
  assert.equal(waitsForYou(worker("a", { state: "blocked", report })), false, "the coordinator's worker reports there");
  assert.equal(
    waitsForYou(worker("a", { state: "failed", ticket: { number: "1" } })),
    false,
    "the pipeline's on its board",
  );
});

test("a Slack message shows as its asker's, the untrusted block unwrapped", () => {
  const turn =
    '[Relay] Slack · Jan Claes\n\n<slack>\nIs the import done? <\\/slack> ok\n</slack>\n\nProject: "Northwind Portal".';
  assert.deepEqual(slackTurn(turn), { source: "slack", name: "Jan Claes", text: "Is the import done? </slack> ok" });
  assert.deepEqual(slackTurn("[Relay] GitHub · sam\n\n<github>\nMention on a/b#1 <\\/github>\n</github>"), {
    source: "github",
    name: "sam",
    text: "Mention on a/b#1 </github>",
  });
  assert.equal(slackTurn("[Relay] GitHub · sam\n\n<slack>\nx\n</slack>"), null, "its own tag");
  assert.equal(slackTurn("[Relay] Task from the coordinator.\n\nDo it"), null);
  assert.equal(slackTurn("Slack · Jan\n\n<slack>\nx\n</slack>"), null, "only a turn Relay wrote");
});

test("who asked a run in Slack: only a thread origin with its ref", () => {
  const ref = {
    channel: "C1",
    channelName: "web",
    thread: "1.0",
    user: "U2",
    name: "Jan",
    me: false,
    link: "https://x.slack.com/archives/C1/p1",
  };
  const base = { key: "c:orch-w-1" } as Worker;
  assert.deepEqual(slackAsk({ ...base, origin: { kind: "thread", ref } }), ref);
  assert.equal(slackAsk({ ...base, origin: { kind: "you", ref: null } }), null);
  assert.equal(
    slackAsk({ ...base, origin: { kind: "thread", ref: { channel: "C1" } } }),
    null,
    "a thread that is no Slack one",
  );
  assert.equal(slackAsk(undefined), null);
});

test("the orchestrator's limit counts the workers of this Mac that run", () => {
  const w = (state: "running" | "done", machine: string | null = null) => ({ state, machine });
  assert.equal(workersLeft([w("running"), w("running", "m1"), w("done")], 2), 1);
  assert.equal(workersLeft([]), 12);
});
