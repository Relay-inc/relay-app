import { test } from "node:test";
import assert from "node:assert/strict";
import { produce, enableMapSet } from "immer";
import { applyAgentEvent, type EventEnv } from "./events.ts";
import { heldAgain, heldToKeep, hold, joinHeld, takeHeld, type Held } from "./queue.ts";
import { initialConversations, type ConversationsState } from "./state.ts";

enableMapSet();
const t = ((key: string) => key) as EventEnv["t"];
const env: EventEnv = { t, selected: "c:1", now: 1000, imageUrl: (mt, data) => `${mt};${data}` };
const img = (n: string) => ({ mt: "image/png", data: n, url: `blob:${n}` });
const msg = (text: string, imgs: Held["imgs"] = [], files: string[] = []): Held => ({ text, imgs, files });
const fresh = (): ConversationsState => ({
  ...initialConversations({ chats: {}, hidden: [], forked: [] }),
  chats: { "c:1": { key: "c:1", project: null, title: "x", at: 0 } },
});
const edit = (state: ConversationsState, change: (draft: ConversationsState) => void) => produce(state, change);
const end = (state: ConversationsState, ok = true) => {
  const effects: ReturnType<typeof applyAgentEvent> = [];
  const next = produce(state, draft => {
    effects.push(...applyAgentEvent(draft, "c:1", { type: "turn_end", ok, error: ok ? null : "boom" }, env));
  });
  return { next, effects };
};
// a turn at work with two messages held
const running = () =>
  edit(fresh(), draft => {
    draft.status["c:1"] = "busy";
    draft.queued["c:1"] = 1;
    hold(draft, "c:1", msg("first", [img("a")]));
    hold(draft, "c:1", msg("second", [], ["/x.txt"]));
  });

test("held messages stay in order, out of the transcript", () => {
  const state = running();
  assert.deepEqual(
    state.held["c:1"].map(item => item.text),
    ["first", "second"],
  );
  assert.equal(state.messages["c:1"], undefined);
  assert.equal(state.waiting["c:1"], undefined);
});

test("held messages join into one: text with blank lines, images and files combined", () => {
  const items = [msg("one", [img("a")], ["/x"]), msg("", [img("b")]), msg("two", [], ["/x", "/y"])];
  assert.deepEqual(joinHeld(items), { text: "one\n\ntwo", images: [img("a"), img("b")], files: ["/x", "/y"] });
});

test("the turn's end sends what is held as the next turn", () => {
  const { next, effects } = end(running());
  assert.deepEqual(
    effects.filter(effect => effect.kind === "send-held"),
    [{ kind: "send-held", key: "c:1" }],
  );
  // the end itself is shown, but no notification: a turn follows
  assert.equal(
    effects.some(effect => effect.kind === "notify"),
    false,
  );
  assert.equal(next.status["c:1"], "idle");
});

test("a turn that failed, or one that ended after a stop, sends nothing", () => {
  assert.equal(
    end(running(), false).effects.some(effect => effect.kind === "send-held"),
    false,
  );
  const stopped = edit(running(), draft => {
    draft.status["c:1"] = "idle";
    draft.queued["c:1"] = 0;
  });
  const late = end(stopped);
  assert.equal(
    late.effects.some(effect => effect.kind === "send-held"),
    false,
  );
  assert.equal(late.next.held["c:1"].length, 2);
});

test("the user's own stop ends an interrupted turn without a word; elsewhere it says so, and the queue stays", () => {
  const interrupted = (state: ConversationsState) => {
    const effects: ReturnType<typeof applyAgentEvent> = [];
    const next = produce(state, draft => {
      effects.push(...applyAgentEvent(draft, "c:1", { type: "turn_end", ok: false, error: "interrupted" }, env));
    });
    return { next, effects };
  };
  const stopped = edit(running(), draft => void (draft.status["c:1"] = "idle"));
  assert.deepEqual(interrupted(stopped), { next: stopped, effects: [] });
  const elsewhere = interrupted(running());
  assert.deepEqual(elsewhere.next.messages["c:1"], [{ kind: "err", text: "work.interrupted" }]);
  assert.equal(elsewhere.next.held["c:1"].length, 2);
  assert.equal(
    elsewhere.effects.some(effect => effect.kind === "send-held"),
    false,
  );
});

test("a turn end with nothing held is as before", () => {
  const { effects } = end(edit(fresh(), draft => void (draft.status["c:1"] = "busy")));
  assert.equal(
    effects.some(effect => effect.kind === "send-held"),
    false,
  );
  assert.equal(
    effects.some(effect => effect.kind === "notify"),
    true,
  );
});

test("send now, edit and remove take one message out and keep the others", () => {
  let taken: Held | undefined;
  const next = edit(running(), draft => {
    taken = { ...takeHeld(draft, "c:1", 0)! };
  });
  assert.equal(taken?.text, "first");
  assert.deepEqual(
    next.held["c:1"].map(item => item.text),
    ["second"],
  );
  // the last one out leaves no empty list behind: the stack goes away
  const none = edit(next, draft => void takeHeld(draft, "c:1", 0));
  assert.equal(none.held["c:1"], undefined);
});

test("held messages come back after a restart, waiting for the user; pictures too big to keep are left out", () => {
  const held = { "c:1": [msg("first", [img("a")]), msg("", [], ["/x.txt"])], "c:2": [msg("", [img("b".repeat(3e6))])] };
  const kept = JSON.parse(JSON.stringify(heldToKeep(held)));
  assert.deepEqual(
    heldAgain(kept, (_, data) => `blob:${data}`),
    { "c:1": held["c:1"].map(item => ({ ...item, wait: true })) },
  );
});
