import { test } from "node:test";
import assert from "node:assert/strict";
import { btwQuestion, outgoing, planSend, refusesImages, sendRequest } from "./send.ts";

const state = (typed: Record<string, string>, outside: Record<string, number> = {}) => ({
  typed,
  attached: [],
  files: [],
  outside,
});

test("what is typed goes, and leaves the composer", () =>
  assert.deepEqual(planSend(state({ "c:1": " hi " }), "c:1"), { kind: "send", key: "c:1", text: "hi", take: true }));

test("a turn running outside the app keeps the typed text in the composer", () =>
  assert.deepEqual(planSend(state({ "c:1": "hi" }, { "c:1": 120 }), "c:1"), { kind: "wait-outside", key: "c:1" }));

test("forced text and Cmd-K leave the composer alone", () => {
  assert.deepEqual(planSend(state({ "c:1": "typed" }), "c:1", "forced"), {
    kind: "send",
    key: "c:1",
    text: "forced",
    take: false,
  });
  assert.deepEqual(planSend(state({ "c:1": "typed" }), "c:1", "ask", "c:2"), {
    kind: "send",
    key: "c:2",
    text: "ask",
    take: false,
  });
});

test("nothing to send, or the waiting view: nothing happens", () => {
  assert.deepEqual(planSend(state({}), "c:1"), { kind: "nothing" });
  assert.deepEqual(planSend(state({ __wait: "x" }), "__wait"), { kind: "nothing" });
});

test("typing in a terminal session forks it", () =>
  assert.deepEqual(planSend(state({ "t:s1": "go on" }), "t:s1"), { kind: "fork", text: "go on", take: true }));

// what the agent gets (Lit's quick-send.test.ts): the project line and a mail wait for the first ordinary message
const contextOf = (project: string) => (project === "Relay" ? "Personal" : undefined);
test("the project goes in front of the first message, once", () => {
  assert.deepEqual(outgoing({ project: "Relay" }, "hi", contextOf), {
    sent: "hi",
    told: "Relay",
    context: "Personal",
    tookMail: false,
    handoff: false,
  });
  assert.deepEqual(outgoing({ project: "Relay", told: "Relay" }, "hi", contextOf), {
    sent: "hi",
    told: "",
    context: "",
    tookMail: false,
    handoff: false,
  });
});
test("a mail to read goes in front of the message", () =>
  assert.deepEqual(outgoing({ project: null, mail: "Mail" }, "hi", contextOf), {
    sent: "Mail\n\nhi",
    told: "",
    context: "",
    tookMail: true,
    handoff: false,
  }));
test("slash commands keep their prefix and defer project and mail context", () =>
  assert.deepEqual(outgoing({ project: "Relay", mail: "Saved mail context" }, "/compact", contextOf), {
    sent: "/compact",
    told: "",
    context: "",
    tookMail: false,
    handoff: false,
  }));
test("the history of the conversation it goes on from comes with a message, not with a slash command", () => {
  const conversation = { project: "Relay", told: "Relay", handoff: true as const };
  assert.equal(outgoing(conversation, "hi", contextOf).handoff, true);
  assert.equal(outgoing(conversation, "/compact", contextOf).handoff, false);
});
test("commands without attachments", () => {
  const codex = ["compact", "review"];
  assert.ok(refusesImages(codex, "/review now"));
  assert.ok(refusesImages(["compact"], "/compact"));
  assert.ok(!refusesImages([], "/compact"));
  assert.ok(!refusesImages(codex, "/compacted"));
  assert.ok(!refusesImages(codex, "review this"));
});

test("a note chip's path reaches every agent in the sent text, nothing of the note inlined", () => {
  const note = "/Users/demo/Vault/Projects/Bea Plan.md";
  for (const provider of ["claude", "codex", "opencode"]) {
    const request = sendRequest({
      key: "chat:x",
      sent: "what changed?",
      files: [note],
      images: [],
      name: "x",
      conversation: undefined,
      model: "",
      effort: "",
      provider,
      machine: null,
      told: "",
      context: "",
    });
    assert.equal(request.provider, provider);
    assert.equal(
      request.text,
      `what changed?\n\n<relay-files>\nAttached files, read them from these paths:\n${note}\n</relay-files>`,
    );
  }
});

test("/btw <question> is a side question, not a message, and goes at once even while a turn runs", () => {
  assert.deepEqual(planSend(state({ "c:1": "/btw what colour? " }), "c:1", undefined, undefined, 0, true), {
    kind: "btw",
    key: "c:1",
    question: "what colour?",
    take: true,
  });
  assert.equal(btwQuestion("/btw"), null);
  assert.equal(btwQuestion("/btwx y"), null);
});

test("/btw goes as an ordinary message where the agent has no side questions", () =>
  assert.deepEqual(planSend(state({ "c:1": "/btw x" }), "c:1"), {
    kind: "send",
    key: "c:1",
    text: "/btw x",
    take: true,
  }));
