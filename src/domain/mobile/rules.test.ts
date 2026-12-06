import { test } from "node:test";
import assert from "node:assert/strict";
import {
  ago,
  changeSummary,
  macDoesNotAnswer,
  matches,
  notPaired,
  sectionsOf,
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
