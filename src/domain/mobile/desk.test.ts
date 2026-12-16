import { test } from "node:test";
import assert from "node:assert/strict";
import { cardWants, deskCommand, matchConversation } from "./desk.ts";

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
