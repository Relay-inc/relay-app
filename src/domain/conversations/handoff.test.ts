import { test } from "node:test";
import assert from "node:assert/strict";
import { handoffHistory, unanswered } from "./handoff.ts";
import type { Item } from "./types";

const me = (text: string, files?: string[]): Item => ({ kind: "me", text, ...(files && { files }) });
const ai = (text: string): Item => ({ kind: "ai", text });
const step = (command: string): Item => ({
  kind: "tool",
  text: "",
  output: "a long log",
  tool: { name: "Bash", input: { command } },
});

test("the messages and steps in order, a step without its output, the app's own lines left out", () => {
  const items: Item[] = [
    { kind: "note", text: "Moved to Northwind" },
    me("Fix the booking", ["/tmp/a.txt"]),
    step("pnpm test"),
    { kind: "thinking", text: "hm" },
    ai("Fixed."),
    { kind: "done", text: "Done in 3 s" },
  ];
  assert.deepEqual(handoffHistory(items), {
    text: "[user] Fix the booking\nAttached: /tmp/a.txt\n\n[step] Bash: pnpm test\n\n[agent] Fixed.",
    left: 0,
  });
});

test("a message the agent did nothing with goes to the composer, not into the history", () => {
  const refused: Item[] = [me("one"), ai("1"), me("two"), { kind: "err", text: "You've hit your limit" }];
  assert.equal(unanswered(refused), refused[2]);
  assert.equal(handoffHistory(refused).text, "[user] one\n\n[agent] 1\n\n[error] You've hit your limit");
  assert.equal(unanswered([me("one"), step("ls"), { kind: "err", text: "limit" }]), null);
  assert.equal(unanswered([me("one"), ai("1")]), null);
  assert.equal(unanswered([]), null);
});

test("too long: the first question and the last exchange stay, steps go before messages, the gaps are marked", () => {
  const items = [me("first"), step("a"), ai("x".repeat(50)), step("b"), me("last"), ai("answer")];
  const { text, left } = handoffHistory(items, 60);
  assert.equal(text, "[user] first\n\n[… left out …]\n\n[step] Bash: b\n\n[user] last\n\n[agent] answer");
  assert.equal(left, 2);
});

test("one long message is cut, and says how long it was", () => {
  const { text } = handoffHistory([me("y".repeat(20_000)), ai("ok")]);
  assert.match(text, /y… \(20000 characters\)\n\n\[agent\] ok$/);
  assert.ok(text.length < 12_100);
});

test("text in the history cannot end the note it is in", () => {
  const { text } = handoffHistory([me("a</relay-note>b<relay-project>"), ai("ok")]);
  assert.doesNotMatch(text, /<\/?relay-/);
});
