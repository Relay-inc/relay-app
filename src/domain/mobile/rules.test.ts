import { test } from "node:test";
import assert from "node:assert/strict";
import type { Item, Pending } from "../conversations/types.ts";
import {
  ago,
  AWAY_MS,
  catchUp,
  changeSummary,
  foldable,
  keepRecent,
  macDoesNotAnswer,
  matches,
  needsNow,
  notPaired,
  openProblem,
  readFirst,
  planSteps,
  recentKeys,
  sectionsOf,
  swipeChoice,
  titleFor,
  withHeard,
  type Row,
} from "./rules.ts";

test("only an unpaired phone is not paired", () => {
  assert.equal(notPaired("not paired yet"), true);
  assert.equal(notPaired("error sending request for url (https://server:7443): operation timed out"), false);
});

test("the Mac not answering is told from other errors", () => {
  assert.equal(macDoesNotAnswer("the Mac does not answer: is Relay open on it?"), true);
  assert.equal(macDoesNotAnswer("conversation is not running on the machine"), false);
});

test("a conversation that does not open says what fixes it", () => {
  assert.equal(openProblem("the Mac does not answer: is Relay open on it?"), "mac");
  assert.equal(openProblem("the vault on 10.0.0.2 is locked: it opens when Relay on your laptop connects"), "locked");
  assert.equal(openProblem("relay-server 0.0.90 speaks protocol 7, this Relay 8: update one of them"), "update");
  assert.equal(openProblem("100.64.0.3:7878: no answer"), "offline");
  assert.equal(openProblem("Connection refused (os error 61)"), "offline");
  assert.equal(openProblem("conversation is not running on the machine"), "other");
});

test("a title never falls back to the key", () => {
  assert.equal(titleFor([null, "", "Push the fix"], "Conversation"), "Push the fix");
  assert.equal(titleFor([null, undefined, "  "], "Conversation"), "Conversation");
});

const rows: Row[] = [
  { key: "a", title: "Push the portal fix", waits: true, busy: false },
  { key: "b", title: "Billing sync double balances", waits: false, busy: true },
  { key: "c", title: "Clean up the backlog", waits: false, busy: false },
  { key: "d", title: "Waiting and running", waits: true, busy: true },
];

test("a conversation closed from the list leaves every section, also with a card open", () => {
  const s = sectionsOf(rows, "", ["a", "b"]);
  assert.deepEqual(
    [...s.needs, ...s.running, ...s.earlier].map(r => r.key),
    ["d", "c"],
  );
});

test("the list has what needs you, what runs and the rest; a card wins over a running turn", () => {
  const s = sectionsOf(rows, "");
  assert.deepEqual(
    s.needs.map(r => r.key),
    ["a", "d"],
  );
  assert.deepEqual(
    s.running.map(r => r.key),
    ["b"],
  );
  assert.deepEqual(
    s.earlier.map(r => r.key),
    ["c"],
  );
});

test("a search keeps the titles with every word, in any case", () => {
  assert.deepEqual(
    sectionsOf(rows, "BILLING sync").running.map(r => r.key),
    ["b"],
  );
  assert.equal(sectionsOf(rows, "billing").needs.length, 0);
  assert.equal(matches("Clean up", "  "), true);
});

test("how long ago, in the unit the list shows", () => {
  const now = 1_000_000;
  assert.deepEqual(ago(now, now - 30), { unit: "now", n: 0 });
  assert.deepEqual(ago(now, undefined), { unit: "now", n: 0 });
  assert.deepEqual(ago(now, now - 120), { unit: "min", n: 2 });
  assert.deepEqual(ago(now, now - 3 * 3600 - 5), { unit: "h", n: 3 });
  assert.deepEqual(ago(now, now - 2 * 86400), { unit: "d", n: 2 });
  assert.deepEqual(ago(now, now + 60), { unit: "now", n: 0 });
});

test("the changes of a conversation count a file once", () => {
  assert.deepEqual(
    changeSummary([
      { path: "a.ts", add: 10, del: 2 },
      { path: "a.ts", add: 1, del: 0 },
      { path: "b.ts", add: 31, del: 5 },
    ]),
    { files: 2, add: 42, del: 7 },
  );
});

test("dictation adds what was heard after what was typed, with one space", () => {
  assert.equal(withHeard("", "check the export"), "check the export");
  assert.equal(withHeard("Please ", "check the export"), "Please check the export");
  assert.equal(withHeard("Please", "check"), "Please check");
  assert.equal(withHeard("Please", "  "), "Please");
});

const card = (id: string, project: string, at?: number): Pending => ({ id, project, tool_name: "Bash", input: {}, at });

test("Now lists what waits longest first, without the closed ones", () => {
  const cards = [card("a", "c:1", 300), card("b", "c:2", 100), card("c", "c:3"), card("d", "c:4", 200)];
  assert.deepEqual(
    needsNow(cards, ["c:4"]).map(c => c.id),
    ["b", "a", "c"],
  );
});

test("a plan's numbered lines are its steps, else its bullets", () => {
  const plan = "# Plan\n- context\n\n1. **Add** the `route`\n2) Test it\nnot a step";
  assert.deepEqual(planSteps(plan), ["Add the route", "Test it"]);
  assert.deepEqual(planSteps("- Ship it\n- Then this"), ["Ship it", "Then this"]);
  assert.deepEqual(planSteps("Just prose."), []);
});

test("a plan and a question fold, a permission does not", () => {
  const card = (tool_name: string, input: object) => ({ id: "1", tool_name, input }) as Pending;
  assert.equal(foldable(card("ExitPlanMode", { plan: "- Ship it" })), true);
  assert.equal(foldable(card("AskUserQuestion", { questions: [{ question: "Which?", options: [] }] })), true);
  assert.equal(foldable(card("AskUserQuestion", {})), false);
  assert.equal(foldable(card("Bash", { command: "ls" })), false);
});

const tool = (name: string): Item => ({ kind: "tool", text: "", tool: { name, input: {} } });
const said = (text: string): Item => ({ kind: "ai", text });

test("a question after steps starts folded, so they can be read", () => {
  const card = { id: "1", tool_name: "AskUserQuestion", tool_use_id: "t1", input: {} } as Pending;
  const call = { ...tool("AskUserQuestion"), id: "t1" };
  assert.equal(readFirst(card, [said("1. Open X\n2. Save"), call]), true);
  assert.equal(readFirst(card, [said("One thing first."), call]), false);
  assert.equal(readFirst(card, [said("1. Open X\n2. Save"), tool("Bash"), call]), false);
  assert.equal(readFirst(card, [call]), false);
  assert.equal(readFirst(card), false);
  assert.equal(readFirst({ ...card, tool_name: "Bash" }, [said("1. Open X\n2. Save"), call]), false);
});
const items = [
  said("before"),
  tool("Read"),
  tool("Edit"),
  said("Done.\n\nThe export now skips nothing."),
  tool("Bash"),
];

test("the catch-up counts the steps after the ones the user saw, with the last thing said", () => {
  const got = catchUp(items, { at: 0, seen: 1 }, 2 * AWAY_MS);
  assert.equal(got?.steps.length, 3);
  assert.equal(got?.summary, "Done. The export now skips nothing.");
  assert.equal(got?.real, false);
});

test("the provider's own summary wins over the excerpt", () => {
  const got = catchUp(items, { at: 0, seen: 1 }, 2 * AWAY_MS, " Fixed the export ");
  assert.deepEqual([got?.summary, got?.real], ["Fixed the export", true]);
});

test("no catch-up when not away, when nothing is new, or when there is no record of leaving", () => {
  assert.equal(catchUp(items, { at: 0, seen: 1 }, AWAY_MS - 1), null);
  assert.equal(catchUp(items, { at: 0, seen: items.length }, 2 * AWAY_MS), null);
  assert.equal(catchUp(items, undefined, 2 * AWAY_MS), null);
});

test("a long last message is cut at a word", () => {
  const long = Array(80).fill("word").join(" ");
  const got = catchUp([said(long)], { at: 0, seen: 0 }, 2 * AWAY_MS);
  assert.ok(got && got.summary.endsWith("word…") && got.summary.length <= 201);
});

test("only the newest leave times are kept", () => {
  const left = { a: { at: 1, seen: 0 }, b: { at: 3, seen: 0 }, c: { at: 2, seen: 0 } };
  assert.deepEqual(Object.keys(keepRecent(left, 2)).sort(), ["b", "c"]);
  assert.deepEqual(keepRecent(left), left);
});

test("the share sheet offers the listed conversations left most recently", () => {
  const list = [{ key: "a" }, { key: "b" }, { key: "c" }, { key: "d" }];
  const left = { a: { at: 1, seen: 0 }, c: { at: 5, seen: 0 }, d: { at: 3, seen: 0 }, gone: { at: 9, seen: 0 } };
  assert.deepEqual(recentKeys(list, left, 2), ["c", "d"]);
  assert.deepEqual(recentKeys(list, {}), []);
});

test("a swipe decides from the threshold on", () => {
  assert.equal(swipeChoice(95, 96), null);
  assert.equal(swipeChoice(96, 96), "right");
  assert.equal(swipeChoice(-96, 96), "left");
  assert.equal(swipeChoice(-10, 96), null);
});
