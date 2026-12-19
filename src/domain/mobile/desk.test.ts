import { test } from "node:test";
import assert from "node:assert/strict";
import { cardWants, deskAddress, deskCommand, deskPrompt, deskReply, matchConversation } from "./desk.ts";

test("what's waiting is a Desk command in English and Dutch, other sentences go to the agent", () => {
  for (const said of ["What's waiting?", "what is waiting", "Hey Relay, what needs me?", "Wat wacht er?"])
    assert.deepEqual(deskCommand(said), { kind: "waiting" }, said);
  assert.equal(deskCommand("what's waiting in the export queue"), null);
  assert.equal(deskCommand("fix the login"), null);
});

test("switch to names a conversation", () => {
  assert.deepEqual(deskCommand("Switch to billing sync."), { kind: "switch", name: "billing sync" });
  assert.deepEqual(deskCommand("ga naar het o2o gesprek"), { kind: "switch", name: "o2o" });
  assert.deepEqual(deskCommand("open the conversation about export"), { kind: "switch", name: "export" });
  // "open" alone is a request for the agent ("open the PR"), not a switch
  assert.equal(deskCommand("open the PR"), null);
});

test("a spoken name finds the title sharing most words, and gives up on a tie", () => {
  const rows = [
    { key: "a", title: "Billing sync double balances" },
    { key: "b", title: "Export skips archived rows" },
    { key: "c", title: "Billing export for Q4" },
  ];
  assert.equal(matchConversation("billing sync", rows), "a");
  assert.equal(matchConversation("archived", rows), "b");
  assert.equal(matchConversation("billing", rows), null); // a and c both match one word
  assert.equal(matchConversation("deploy", rows), null);
  assert.equal(matchConversation("balance", rows), "a"); // "balance" starts "balances"
});

test("a card says what it wants", () => {
  assert.deepEqual(
    cardWants({ tool_name: "AskUserQuestion", input: { questions: [{ question: "Keep it?" }] } } as never),
    {
      kind: "asks",
      what: "Keep it?",
    },
  );
  assert.equal(cardWants({ tool_name: "Bash", input: {} } as never).kind, "runs");
  assert.equal(cardWants({ tool_name: "ExitPlanMode", input: {} } as never).kind, "plan");
  assert.deepEqual(cardWants({ tool_name: "Write", input: {} } as never), { kind: "uses", what: "Write" });
});

test("hey relay addresses the Desk agent; without it the words go to the conversation", () => {
  assert.equal(deskAddress("Hey Relay, which one is about billing?"), "which one is about billing?");
  assert.equal(deskAddress("hey relay what did the export do"), "what did the export do");
  assert.equal(deskAddress("hey relay"), null);
  assert.equal(deskAddress("hey relayer"), null);
  // how speech recognition hears "relay"
  for (const said of [
    "Hey Riley, what's next?",
    "hey rely what's next",
    "Hey Reilly: what's next",
    "hey re-lay what's next",
    "Hey relais, what's next",
  ])
    assert.equal(deskAddress(said), said.includes("next?") ? "what's next?" : "what's next", said);
  assert.equal(deskAddress("hey really what's next"), null);
  assert.deepEqual(deskCommand("Hey Riley, what's waiting?"), { kind: "waiting" });
  assert.deepEqual(deskCommand("hey riley switch to billing"), { kind: "switch", name: "billing" });
  assert.equal(deskAddress("ask relay about it"), null);
});

test("the Desk prompt numbers the conversations with their state", () => {
  const prompt = deskPrompt("which one is stuck?", [
    { title: "Billing sync", busy: true, current: true, waits: "", recap: "Import runs" },
    { title: "Contact sync", busy: false, current: false, waits: "a plan to approve", recap: "" },
  ]);
  assert.match(prompt, /^1\. Billing sync \(voice mode is here\) · working · last turn: Import runs$/m);
  assert.match(prompt, /^2\. Contact sync · idle · waits on the user: a plan to approve$/m);
  assert.match(prompt, /The user said: which one is stuck\?$/);
});

test("the Desk reply says its words and moves on with SWITCH, a number out of range moves nowhere", () => {
  assert.deepEqual(deskReply("Contact sync waits on your plan.\nSWITCH 2", 2), {
    say: "Contact sync waits on your plan.",
    to: 1,
  });
  assert.deepEqual(deskReply("Nothing is stuck.", 2), { say: "Nothing is stuck.", to: null });
  assert.deepEqual(deskReply("Here.\nSWITCH: 9", 2), { say: "Here.", to: null });
});
