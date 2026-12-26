import { test } from "node:test";
import assert from "node:assert/strict";
import { produce, enableMapSet } from "immer";
import {
  applyAgentEvent,
  attachLate,
  contextOf,
  learnWindow,
  settleWaiting,
  toItems,
  unwritten,
  withLive,
  type EventEnv,
} from "./events.ts";
import { initialConversations, type ConversationsState } from "./state.ts";
import type { Item } from "./types.ts";

enableMapSet();
const t = ((key: string, params?: Record<string, string | number>) =>
  params ? `${key} ${JSON.stringify(params)}` : key) as EventEnv["t"];
const env: EventEnv = { t, selected: "c:open", now: 1000, imageUrl: (mt, data) => `${mt};${data}` };
const fresh = (): ConversationsState => ({
  ...initialConversations({ chats: {}, hidden: [], forked: [] }),
  chats: { "c:1": { key: "c:1", project: null, title: "x", at: 0 } },
});
const run = (state: ConversationsState, ...events: Parameters<typeof applyAgentEvent>[2][]) => {
  const effects: ReturnType<typeof applyAgentEvent> = [];
  const next = produce(state, draft => {
    for (const event of events) effects.push(...applyAgentEvent(draft, "c:1", event, env));
  });
  return { next, effects };
};

test("text deltas append to the answer, a whole block starts a new one", () => {
  const { next } = run(
    fresh(),
    { type: "text", text: "Hel", delta: true },
    { type: "text", text: "lo", delta: true },
    { type: "text", text: "Second", delta: false },
    { type: "text", text: "!", delta: true },
  );
  assert.deepEqual(next.messages["c:1"], [
    { kind: "ai", text: "Hello" },
    { kind: "ai", text: "Second!" },
  ]);
});

test("Remote Control: the session shows once it answers, its bridge state follows, off or an exit clears it", () => {
  // the bridge says "ready" before the answer: not yet a switch
  const early = run(fresh(), { type: "remote", on: true, state: "ready" }).next;
  assert.equal(early.remote["c:1"], undefined);
  const on = run(early, { type: "remote", on: true, url: "https://claude.ai/code/session_x" }).next;
  assert.deepEqual(on.remote["c:1"], { url: "https://claude.ai/code/session_x", state: "ready" });
  const connected = run(on, { type: "remote", on: true, state: "connected" }).next;
  assert.equal(connected.remote["c:1"].state, "connected");
  assert.equal(run(connected, { type: "remote", on: false }).next.remote["c:1"], undefined);
  assert.equal(run(connected, { type: "exit" }).next.remote["c:1"], undefined);
  // it did not turn on: the reason is in the conversation
  const refused = run(fresh(), { type: "remote", on: false, state: "Remote Control cannot be enabled" }).next;
  assert.deepEqual(refused.messages["c:1"], [{ kind: "err", text: "Remote Control cannot be enabled" }]);
});

test("a message typed on the phone goes into the conversation as the user's", () => {
  const { next } = run(fresh(), { type: "said", text: "from the phone" }, { type: "text", text: "ok", delta: false });
  assert.deepEqual(
    next.messages["c:1"].map(item => [item.kind, item.text]),
    [
      ["me", "from the phone"],
      ["ai", "ok"],
    ],
  );
});

test("thinking streams into its own item, apart from the answer", () => {
  const { next } = run(
    fresh(),
    { type: "thinking", text: "Hm", delta: false },
    { type: "thinking", text: "m", delta: true },
    { type: "text", text: "Ok", delta: false },
    { type: "text", text: "!", delta: true },
  );
  assert.deepEqual(next.messages["c:1"], [
    { kind: "thinking", text: "Hmm" },
    { kind: "ai", text: "Ok!" },
  ]);
  assert.equal(next.status["c:1"], "busy");
});

test("a delta only replaces the streaming item: the items before it keep their identity", () => {
  const { next: before } = run(
    fresh(),
    { type: "text", text: "first", delta: false },
    { type: "text", text: "a", delta: false },
  );
  const { next: after } = run(before, { type: "text", text: "b", delta: true });
  assert.equal(after.messages["c:1"][0], before.messages["c:1"][0]);
  assert.notEqual(after.messages["c:1"][1], before.messages["c:1"][1]);
  assert.equal(after.chats, before.chats);
  assert.equal(after.messages["c:1"][1].text, "ab");
});

test("a tool starts running and ends ok or with an error", () => {
  const { next } = run(
    fresh(),
    { type: "tool_call", id: "t1", name: "Read", input: { file_path: "/v/A.md" } },
    { type: "tool_call", id: "t2", name: "Bash", input: { command: "ls" } },
  );
  assert.equal(next.messages["c:1"][0].state, "run");
  assert.equal(next.messages["c:1"][0].path, "/v/A.md");
  const { next: done } = run(
    next,
    { type: "tool_result", id: "t1", error: false },
    { type: "tool_result", id: "t2", error: true },
    { type: "patch", id: "t1", hunks: [{ oldStart: 3, newStart: 3, lines: ["-a", "+b"] }] },
    { type: "tool_images", id: "t1", images: [{ media_type: "image/png", data: "AA==" }] },
    { type: "tool_output", id: "t2", text: "boom" },
  );
  assert.deepEqual(
    done.messages["c:1"].map(item => item.state),
    ["ok", "err"],
  );
  assert.equal(done.messages["c:1"][0].hunks?.[0].oldStart, 3);
  assert.deepEqual(done.messages["c:1"][0].imgs, ["image/png;AA=="]);
  assert.equal(done.messages["c:1"][1].output, "boom");
});

test("a mail tool marks the conversation as touching mail, once", () => {
  const { next, effects } = run(fresh(), { type: "tool_call", id: "m", name: "mcp__relay-mail__read", input: {} });
  assert.equal(next.chats["c:1"].fromMail, true);
  assert.deepEqual(effects, [{ kind: "save-chats" }]);
  assert.deepEqual(run(next, { type: "tool_call", id: "n", name: "mcp__relay-mail__read", input: {} }).effects, []);
  // read by a subagent: no tool call in the conversation, the app says it
  assert.equal(run(fresh(), { type: "mail_read" }).next.chats["c:1"].fromMail, true);
});

test("an Artifact open asks to show the page; any other Artifact call does not", () => {
  const url = "https://claude.ai/artifact/abc";
  const open = run(fresh(), { type: "tool_call", id: "a", name: "Artifact", input: { action: "open", url } });
  assert.deepEqual(open.effects, [{ kind: "artifact", key: "c:1", url }]);
  assert.deepEqual(
    run(fresh(), { type: "tool_call", id: "b", name: "Artifact", input: { action: "read", url } }).effects,
    [],
  );
  assert.deepEqual(
    run(fresh(), { type: "tool_call", id: "c", name: "Artifact", input: { action: "open" } }).effects,
    [],
  );
});

test("a publish that asks to open its page asks to show it; one that does not, not", () => {
  const artifact = { url: "https://claude.ai/artifact/new", open: true };
  const call = { type: "tool_call" as const, id: "p", name: "Artifact", input: {} };
  const opened = run(fresh(), call, { type: "artifact", id: "p", artifact });
  assert.deepEqual(opened.effects, [{ kind: "artifact", key: "c:1", url: artifact.url }]);
  assert.deepEqual(
    run(fresh(), call, { type: "artifact", id: "p", artifact: { ...artifact, open: false } }).effects,
    [],
  );
});

test("a turn Claude started itself gets a note where it began, also after a turn that left no Done", () => {
  const before = produce(fresh(), draft => {
    draft.messages["c:1"] = [
      { kind: "me", text: "hi" },
      { kind: "ai", text: "The dashboard is up." },
    ];
  });
  const { next } = run(
    before,
    { type: "text", text: "Answered the comment.", delta: false },
    { type: "woke" },
    { type: "turn_end", ok: true, error: null, usage: null, duration_ms: 1 },
  );
  assert.deepEqual(
    next.messages["c:1"].map(i => i.kind),
    ["me", "ai", "note", "ai", "done"],
  );
});
test("a turn that ends ok: done with its duration, idle, a banner with the last answer, unseen when not open", () => {
  const busy = produce(fresh(), draft => {
    draft.status["c:1"] = "busy";
    draft.queued["c:1"] = 1;
  });
  const { next, effects } = run(
    busy,
    { type: "text", text: "All set", delta: false },
    { type: "turn_end", ok: true, duration_ms: 3000 },
  );
  assert.equal(next.status["c:1"], "idle");
  assert.equal(next.queued["c:1"], 0);
  assert.deepEqual(next.messages["c:1"].at(-1), {
    kind: "done",
    text: 'work.doneIn {"d":"3 s"}',
    at: 1000,
    receipt: { edits: 0, errors: 0, agents: 0 },
  });
  assert.ok(next.unseen.has("c:1"));
  assert.equal(next.chats["c:1"].at, 1000);
  assert.deepEqual(effects, [
    { kind: "notify", key: "c:1", body: "All set" },
    { kind: "save-chats" },
    { kind: "snapshot" },
  ]);
});

test("the end of a turn counts what that turn did since the last end, and what it cost", () => {
  const call = (id: string, name: string) => ({ type: "tool_call" as const, id, name, input: {} });
  const { next } = run(
    fresh(),
    call("e0", "Edit"),
    { type: "turn_end", ok: true },
    call("e1", "Edit"),
    call("w1", "Write"),
    { type: "tool_result", id: "w1", error: true },
    call("a1", "Agent"),
    call("r1", "Read"),
    { type: "turn_end", ok: true, usage: { input: 1, output: 1, cacheRead: 0, cacheWrite: 0, cost: 0.04 } },
  );
  assert.deepEqual(next.messages["c:1"].at(-1)?.receipt, { edits: 1, errors: 1, agents: 1, cost: 0.04 });
});

test("a turn end with more queued keeps the conversation busy and quiet", () => {
  const busy = produce(fresh(), draft => {
    draft.status["c:1"] = "busy";
    draft.queued["c:1"] = 2;
  });
  const { next, effects } = run(busy, { type: "turn_end", ok: true });
  assert.equal(next.status["c:1"], "busy");
  assert.equal(next.messages["c:1"], undefined);
  assert.ok(!effects.some(effect => effect.kind === "notify"));
});

test("a turn that fails shows the error and says so in the banner", () => {
  const busy = produce(fresh(), draft => {
    draft.status["c:1"] = "busy";
    draft.queued["c:1"] = 1;
  });
  const { next, effects } = run(busy, { type: "turn_end", ok: false, error: "rate limited" });
  assert.deepEqual(next.messages["c:1"], [{ kind: "err", text: "rate limited" }]);
  assert.equal(next.status["c:1"], "idle");
  assert.deepEqual(effects[0], { kind: "notify", key: "c:1", body: "rate limited" });
  const { next: unknown } = run(busy, { type: "turn_end", ok: false });
  assert.deepEqual(unknown.messages["c:1"], [{ kind: "err", text: "err.unknown" }]);
});

test("a turn refused for a missing login becomes one sign-in card, without the agent's own line", () => {
  const refused = "Not logged in \u00b7 Please run /login";
  const said = produce(fresh(), draft => {
    draft.status["c:1"] = "busy";
    draft.messages["c:1"] = [
      { kind: "me", text: "hi" },
      { kind: "ai", text: refused },
    ];
  });
  const { next } = run(said, { type: "turn_end", ok: false, error: refused });
  assert.deepEqual(next.messages["c:1"], [
    { kind: "me", text: "hi" },
    { kind: "err", text: refused, login: true },
  ]);
  // Codex without a login: the API's refusal
  const codex =
    "unexpected status 401 Unauthorized: Missing bearer or basic authentication in header, url: https://api.openai.com/v1/responses";
  const { next: card } = run(said, { type: "turn_end", ok: false, error: codex });
  assert.deepEqual(card.messages["c:1"]?.at(-1), { kind: "err", text: codex, login: true });
  // another failure keeps the answer above it and gets no button
  const { next: other } = run(said, { type: "turn_end", ok: false, error: "rate limited" });
  assert.deepEqual(other.messages["c:1"], [...(said.messages["c:1"] ?? []), { kind: "err", text: "rate limited" }]);
});

test("the process exiting during a turn is an interruption; after it, nothing is said", () => {
  const busy = produce(fresh(), draft => {
    draft.status["c:1"] = "busy";
    draft.queued["c:1"] = 3;
  });
  const { next, effects } = run(busy, { type: "exit" });
  assert.deepEqual(next.messages["c:1"], [{ kind: "err", text: "work.interrupted" }]);
  assert.equal(next.status["c:1"], "idle");
  assert.equal(next.queued["c:1"], 0);
  assert.deepEqual(effects, [{ kind: "notify", key: "c:1", body: "work.interrupted" }]);
  const idle = run(next, { type: "exit" });
  assert.equal(idle.next.messages["c:1"].length, 1);
  assert.deepEqual(idle.effects, []);
});

test("an event the app does not show changes nothing", () => {
  const state = fresh();
  const { next, effects } = run(state, { type: "session", id: "s" });
  assert.equal(next, state);
  assert.deepEqual(effects, []);
});

test("compacting shows a line that the boundary resolves, and keeps the history", () => {
  const { next } = run(
    fresh(),
    { type: "text", text: "earlier", delta: false },
    { type: "context", used: 150_000 },
    { type: "compacting" },
  );
  assert.deepEqual(next.messages["c:1"][1], { kind: "compact", text: "compact.running", state: "run" });
  const done = run(next, { type: "compacted", trigger: "auto", pre_tokens: 170_000, post_tokens: 9_000 }).next;
  assert.deepEqual(done.messages["c:1"], [
    { kind: "ai", text: "earlier" },
    { kind: "compact", text: "compact.auto · 170k → 9k", state: "ok" },
  ]);
  assert.deepEqual(done.context["c:1"], { used: 9_000, window: 200_000 });
});

test("a compaction without a boundary fails with the turn, and one without sizes shows no numbers", () => {
  const failed = run(fresh(), { type: "compacting" }, { type: "turn_end", ok: true }).next;
  assert.equal(failed.messages["c:1"][0].state, "err");
  const bare = run(fresh(), { type: "context", used: 5 }, { type: "compacted" }).next;
  assert.deepEqual(bare.messages["c:1"], [{ kind: "compact", text: "compact.done", state: "ok" }]);
  assert.equal(bare.context["c:1"], undefined); // the size after is unknown: no number rather than a stale one
});

test("a turn summary is kept for the sidebar, its needs_action is gone once the next turn starts, /clear drops it", () => {
  let { next } = run(fresh(), {
    type: "turn_summary",
    category: "blocked",
    detail: "Which colour?",
    needs_action: "Pick blue or green",
  });
  assert.deepEqual(next.recap["c:1"], { detail: "Which colour?", needs: "Pick blue or green" });
  // only the latest is kept; an empty one says nothing and leaves it
  next = run(next, { type: "turn_summary", category: "", detail: "", needs_action: "" }).next;
  assert.equal(next.recap["c:1"].needs, "Pick blue or green");
  next = run(next, { type: "working" }).next;
  assert.deepEqual(next.recap["c:1"], { detail: "Which colour?", needs: "" });
  next = run(next, { type: "turn_summary", category: "completed", detail: "Painted it blue", needs_action: "" }).next;
  assert.deepEqual(next.recap["c:1"], { detail: "Painted it blue", needs: "" });
  assert.equal(run(next, { type: "reset" }).next.recap["c:1"], undefined);
});

test("context follows the latest message, takes the window a result names, and goes with /clear", () => {
  let { next } = run(fresh(), { type: "context", used: 40_000 });
  assert.deepEqual(next.context["c:1"], { used: 40_000, window: 200_000 });
  next = run(next, { type: "context", window: 1_000_000 }, { type: "context", used: 100_000 }).next;
  assert.deepEqual(next.context["c:1"], { used: 100_000, window: 1_000_000 });
  assert.equal(run(next, { type: "reset" }).next.context["c:1"], undefined);
});

test("a transcript shows its compaction boundary and ends with the context it left", () => {
  const history: Parameters<typeof toItems>[0] = [
    { type: "context", used: 170_000 },
    { type: "compacted", trigger: "manual", pre_tokens: 170_000, post_tokens: 9_000 },
    { type: "context", used: 9_500 },
  ];
  assert.deepEqual(
    toItems(history, () => "", t),
    [{ kind: "compact", text: "compact.done · 170k → 9k", state: "ok" }],
  );
  assert.deepEqual(contextOf(history), { used: 9_500, window: 200_000 });
});

test("a reported window stays with the conversation, and a transcript counts against it", () => {
  const { next, effects } = run(fresh(), { type: "context", window: 1_000_000 });
  assert.equal(next.chats["c:1"].window, 1_000_000);
  assert.deepEqual(effects, [{ kind: "save-chats" }]);
  assert.deepEqual(run(next, { type: "context", window: 1_000_000 }).effects, []); // the same window saves nothing
  const history: Parameters<typeof toItems>[0] = [{ type: "context", used: 150_000 }];
  assert.deepEqual(contextOf(history, 1_000_000), { used: 150_000, window: 1_000_000 });
  // no window known: more than 200k can only be a 1M model's
  assert.deepEqual(contextOf(history), { used: 150_000, window: 200_000 });
  assert.deepEqual(contextOf([{ type: "context", used: 300_000 }]), { used: 300_000, window: 1_000_000 });
});

test("a transcript's message carries the time of its line, one without a time line has none", () => {
  const history: Parameters<typeof toItems>[0] = [
    { type: "user", text: "first", images: [] },
    { type: "time", at: "2026-10-14T12:30:00.000Z" },
    { type: "user", text: "second", images: [] },
  ];
  assert.deepEqual(
    toItems(history, () => "", t).map(item => item.at),
    [undefined, Date.parse("2026-10-14T12:30:00.000Z")],
  );
});

test("a transcript's tool step shows the images its result held", () => {
  const items = toItems(
    [
      { type: "tool_call", id: "t1", name: "Read", input: { file_path: "/v/shot.png" } },
      { type: "tool_images", id: "t1", images: [{ media_type: "image/png", data: "AA==" }] },
      { type: "tool_call", id: "t2", name: "Bash", input: { command: "ls" } },
      { type: "tool_output", id: "t2", text: "a.md" },
    ],
    (mt, data) => `${mt};${data}`,
    t,
  );
  assert.deepEqual(items[0].imgs, ["image/png;AA=="]);
  assert.equal(items[1].output, "a.md");
});

test("a result read in a later piece than its call lands on that call, and only a command's shows as output", () => {
  const shown = toItems(
    [
      { type: "tool_call", id: "t1", name: "Bash", input: { command: "make" } },
      { type: "tool_call", id: "t2", name: "Read", input: { file_path: "/v/shot.png" } },
    ],
    () => "",
    t,
  );
  const later: Parameters<typeof toItems>[0] = [
    { type: "tool_output", id: "t1", text: "built" },
    { type: "tool_images", id: "t2", images: [{ media_type: "image/png", data: "AA==" }] },
    { type: "tool_output", id: "t2", text: "the file" },
    { type: "tool_output", id: "gone", text: "x" },
  ];
  assert.deepEqual(
    toItems(later, () => "", t),
    [],
  );
  attachLate(shown, later, (mt, data) => `${mt};${data}`);
  assert.deepEqual([shown[0].output, shown[1].output, shown[1].imgs], ["built", undefined, ["image/png;AA=="]]);
});

// two messages sent to Claude Code, neither read yet
const sentTwo = () =>
  produce(fresh(), draft => {
    draft.status["c:1"] = "busy";
    draft.queued["c:1"] = 2;
    draft.waiting["c:1"] = [
      { kind: "me", text: "one" },
      { kind: "me", text: "two" },
    ];
  });

test("a message sent during a turn joins it where Claude reads it, and one turn end answers both", () => {
  const { next } = run(
    sentTwo(),
    { type: "picked", text: "one (with context)" },
    { type: "text", text: "ok", delta: false },
    { type: "picked", text: "two" },
    { type: "text", text: "hi", delta: false },
    { type: "turn_end", ok: true },
  );
  assert.deepEqual(
    next.messages["c:1"].map(item => item.text),
    ["one", "ok", "two", "hi", "work.done"],
  );
  assert.equal(next.status["c:1"], "idle");
  assert.equal(next.queued["c:1"], 0);
  assert.equal(next.waiting["c:1"].length, 0);
});

test("a message Claude keeps for its own turn waits through the first turn's end", () => {
  const first = run(
    sentTwo(),
    { type: "picked", text: "one" },
    { type: "text", text: "ok", delta: false },
    {
      type: "turn_end",
      ok: true,
    },
  ).next;
  assert.equal(first.status["c:1"], "busy");
  assert.deepEqual(first.waiting["c:1"], [{ kind: "me", text: "two" }]);
  const { next } = run(first, { type: "picked", text: "two" }, { type: "turn_end", ok: true });
  assert.equal(next.status["c:1"], "idle");
  assert.deepEqual(
    next.messages["c:1"].map(item => item.text),
    ["one", "ok", "two", "work.done"],
  );
});

test("an echo that never came does not leave the newest message waiting", () => {
  const stuck = produce(fresh(), draft => {
    draft.status["c:1"] = "busy";
    draft.queued["c:1"] = 3;
    draft.waiting["c:1"] = [
      { kind: "me", text: "" },
      { kind: "me", text: "test" },
      { kind: "me", text: "reply with X" },
    ];
  });
  const { next } = run(stuck, { type: "picked", text: "test" });
  assert.deepEqual(
    next.messages["c:1"].map(item => item.text),
    ["", "test"],
  );
  assert.deepEqual(next.waiting["c:1"], [{ kind: "me", text: "reply with X" }]);
  assert.equal(next.taken["c:1"], 2);
});

test("a turn that echoes nothing (a slash command) takes up the oldest waiting message", () => {
  const sent = produce(fresh(), draft => {
    draft.queued["c:1"] = 1;
    draft.waiting["c:1"] = [{ kind: "me", text: "/cost" }];
  });
  const answered = run(sent, { type: "text", text: "$0.12", delta: false }, { type: "turn_end", ok: true }).next;
  assert.deepEqual(
    answered.messages["c:1"].map(item => item.text),
    ["/cost", "$0.12", "work.done"],
  );
  const cleared = run(sent, { type: "turn_end", ok: true }).next;
  assert.deepEqual(cleared.messages["c:1"][0], { kind: "me", text: "/cost" });
  assert.equal(cleared.status["c:1"], "idle");
});

test("Relay's own turn is answered without taking up the user's waiting message", () => {
  const sent = produce(fresh(), draft => {
    draft.queued["c:1"] = 2;
    draft.waiting["c:1"] = [{ kind: "me", text: "mine" }];
  });
  const { next } = run(
    sent,
    { type: "picked", text: "[Relay] Report" },
    { type: "text", text: "noted", delta: false },
    {
      type: "turn_end",
      ok: true,
    },
  );
  assert.deepEqual(next.waiting["c:1"], [{ kind: "me", text: "mine" }]);
  assert.equal(next.status["c:1"], "busy");
});

test("waiting messages show in the conversation when the process exits", () => {
  const { next } = run(sentTwo(), { type: "exit" });
  assert.deepEqual(
    next.messages["c:1"].map(item => item.text),
    ["one", "two", "work.interrupted"],
  );
  assert.equal(next.waiting["c:1"], undefined);
});

test("a message sent while a turn Claude started itself runs waits for its echo", () => {
  const working = run(fresh(), { type: "text", text: "The task finished", delta: false }).next;
  const sent = produce(working, draft => {
    draft.queued["c:1"] = 2;
    draft.waiting["c:1"] = [{ kind: "me", text: "and now?" }];
  });
  const more = run(sent, { type: "text", text: ", all good", delta: true }).next;
  assert.deepEqual(more.waiting["c:1"], [{ kind: "me", text: "and now?" }]);
  const { next } = run(more, { type: "picked", text: "and now?" }, { type: "turn_end", ok: true });
  assert.equal(next.status["c:1"], "idle");
  assert.equal(next.messages["c:1"][1].text, "and now?");
});

test("a model's window is learned from the context event that names it", () => {
  const windows = { "claude-haiku-5-5": 200_000 };
  const learned = learnWindow(windows, "claude-opus-5-5", { type: "context", window: 1_000_000 });
  assert.deepEqual(learned, { "claude-haiku-5-5": 200_000, "claude-opus-5-5": 1_000_000 });
  // nothing new: the same object, so nothing is stored
  assert.equal(learnWindow(learned, "claude-opus-5-5", { type: "context", window: 1_000_000 }), learned);
  assert.equal(learnWindow(learned, "claude-opus-5-5", { type: "context", used: 9_000 }), learned);
  assert.equal(learnWindow(learned, undefined, { type: "context", window: 200_000 }), learned);
});

test("a suggested next message waits for the idle conversation and goes with the next turn, a reset or the process", () => {
  const ended = run(fresh(), { type: "text", text: "done", delta: false }, { type: "turn_end", ok: true }).next;
  const s = run(ended, { type: "suggestion", text: "run the tests" }).next;
  assert.equal(s.suggestion["c:1"], "run the tests");
  assert.equal(run(s, { type: "working" }).next.suggestion["c:1"], undefined);
  assert.equal(run(s, { type: "reset" }).next.suggestion["c:1"], undefined);
  assert.equal(run(s, { type: "exit" }).next.suggestion["c:1"], undefined);
  // one that arrives while a turn runs (the CLI is a step behind) is stale
  assert.equal(
    run(fresh(), { type: "working" }, { type: "suggestion", text: "late" }).next.suggestion["c:1"],
    undefined,
  );
});

test("a SendUserFile result puts the files and caption on its call", () => {
  const { next } = run(
    fresh(),
    { type: "tool_call", id: "s", name: "SendUserFile", input: { files: ["chart.png"] } },
    { type: "sent_files", id: "s", files: ["/work/chart.png"], caption: "The chart" },
  );
  assert.deepEqual(next.messages["c:1"][0].sent, { files: ["/work/chart.png"], caption: "The chart" });
});

test("a resync where the server runs no turn ends one whose end was lost, and leaves the others", () => {
  const busy = produce(fresh(), draft => {
    draft.status["c:1"] = "busy";
    draft.queued["c:1"] = 1;
  });
  const ended = run(busy, { type: "resync", busy: false }).next;
  assert.equal(ended.status["c:1"], "idle");
  assert.equal(ended.queued["c:1"], 0);
  assert.equal(run(busy, { type: "resync", busy: true }).next.status["c:1"], "busy");
  // the desktop's resync says nothing about it
  assert.equal(run(busy, { type: "resync" }).next.status["c:1"], "busy");
});

test("another agent's message is its own line, not the user's words", () => {
  const { next } = run(fresh(), { type: "agent_message", from: "a1", text: "klaar" });
  assert.deepEqual(next.messages["c:1"]?.at(-1), { kind: "agent", text: "klaar", from: "a1" });
});

test("events before the conversation is read leave it partial, a reset or a resync does not", () => {
  const { next } = run(fresh(), { type: "text", text: "tail", delta: false });
  assert.ok(next.partial.has("c:1"), "its transcript still has to be read");
  const read = produce(next, draft => {
    draft.messages["c:1"] = [{ kind: "ai", text: "whole" }];
    draft.partial.delete("c:1");
  });
  assert.ok(!run(read, { type: "resync" }).next.partial.has("c:1"));
  assert.ok(!run(next, { type: "reset" }).next.partial.has("c:1"));
  assert.deepEqual(run(read, { type: "resync" }).next.messages["c:1"], [{ kind: "ai", text: "whole" }]);
});

test("a transcript that lands keeps what came while it was on its way, once", () => {
  const me: Item = { kind: "me", text: "yes" };
  const ai = (text: string): Item => ({ kind: "ai", text });
  const tool = (state: Item["state"]): Item => ({ kind: "tool", id: "t1", text: "Bash", state });
  const done: Item = { kind: "done", text: "Done" };
  const read = [me, tool("ok"), ai("The export is ready.")];
  assert.deepEqual(withLive(read, []), read);
  // later than the transcript: added in order, also the same word said again
  assert.deepEqual(withLive(read, [done, me]), [...read, done, me]);
  // in it already, whole or from halfway the block; a line only live events make goes with what follows it
  assert.deepEqual(withLive(read, [{ kind: "thinking", text: "hm" }, ai("is ready."), done]), [...read, done]);
  // a call that got its result meanwhile keeps it
  assert.deepEqual(withLive(read, [tool("err"), ai("Next.")]), [me, tool("err"), read[2], ai("Next.")]);
});

test("a resync that ends a turn sends what was held for it, not what waits for the user", () => {
  const busy = (wait?: true) =>
    produce(fresh(), draft => {
      draft.status["c:1"] = "busy";
      draft.queued["c:1"] = 1;
      draft.held["c:1"] = [{ text: "next", imgs: [], files: [], wait }];
    });
  const held = { kind: "send-held", key: "c:1" } as const;
  assert.deepEqual(run(busy(), { type: "resync", busy: false }).effects, [held]);
  assert.deepEqual(run(busy(true), { type: "resync", busy: false }).effects, []);
  assert.deepEqual(run(busy(), { type: "resync", busy: true }).effects, []);
  const ended = { type: "turn_end", ok: true, error: null } as const;
  assert.ok(run(busy(), ended).effects.some(effect => effect.kind === "send-held"));
  assert.ok(!run(busy(true), ended).effects.some(effect => effect.kind === "send-held"));
});

test("a waiting message the transcript has is taken up, the same words said before are not it", () => {
  const me = (text: string, at: number): Item => ({ kind: "me", text, at });
  const waiting = produce(fresh(), draft => {
    draft.status["c:1"] = "busy";
    draft.taken["c:1"] = 1;
    draft.waiting["c:1"] = [me("go on", 1_000_000)];
  });
  const settle = (read: Item[]) => produce(waiting, draft => settleWaiting(draft, "c:1", read));
  assert.equal(settle([me("go on", 500_000)]).waiting["c:1"].length, 1);
  const taken = settle([me("Mail from Ada\n\ngo on", 1_002_000)]);
  assert.equal(taken.waiting["c:1"], undefined);
  assert.equal(taken.taken["c:1"], 2);
});

test("a transcript that lands keeps a message just sent and an answer half streamed", () => {
  const me: Item = { kind: "me", text: "yes", at: 1_000_000 };
  const old: Item = { kind: "me", text: "yes", at: 5_000 };
  const half: Item = { kind: "ai", text: "The export" };
  assert.deepEqual(unwritten([old], [old, me], false), [me]);
  assert.deepEqual(unwritten([old, { ...me }], [old, me], false), []);
  assert.deepEqual(unwritten([me], [me, half], true), [half]);
  // whole in it already, or no turn that would go on with it
  assert.deepEqual(unwritten([me, { kind: "ai", text: "The export is ready." }], [me, half], true), []);
  assert.deepEqual(unwritten([me], [me, half], false), []);
});

test("a tool call that is replayed shows once", () => {
  const call = { type: "tool_call", id: "t1", name: "Read", input: {} } as const;
  assert.equal(run(fresh(), call, call).next.messages["c:1"].length, 1);
});
