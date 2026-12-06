import { test } from "node:test";
import assert from "node:assert/strict";
import { clean, clock, meetingOf, noteLines, parsePhoneRecording, withLines } from "./record.ts";

const raw = {
  v: 1,
  id: "20261206143201",
  chunks: 3,
  started: Date.UTC(2026, 11, 6, 13, 32, 1),
  meeting: null,
  marks: [{ at: 2000, label: "  budget\n decision " }, { at: 1000, label: "" }, { label: "no time" }],
  notes: [
    { at: 1500, text: "Ask Laurent about the quota" },
    { at: 3000, text: "   " },
  ],
};

test("the timer reads m:ss, then h:mm:ss", () => {
  assert.equal(clock(0), "0:00");
  assert.equal(clock(65_900), "1:05");
  assert.equal(clock(3_600_000 + 61_000), "1:01:01");
  assert.equal(clock(-5), "0:00");
});

test("a label is one short line", () => {
  assert.equal(clean("  budget\n decision ", 60), "budget decision");
  assert.equal(clean("x".repeat(100), 10), "xxxxxxxxxx");
});

test("the manifest is read as the phone wrote it, and what is wrong with it is left out", () => {
  const rec = parsePhoneRecording(raw)!;
  assert.equal(rec.id, "20261206143201");
  assert.equal(rec.chunks, 3);
  assert.deepEqual(rec.marks, [
    { at: 2000, label: "budget decision" },
    { at: 1000, label: "" },
  ]);
  assert.deepEqual(rec.notes, [{ at: 1500, text: "Ask Laurent about the quota" }]);
  assert.equal(rec.meeting, null);
  assert.equal(parsePhoneRecording({ chunks: 1 }), null);
  assert.equal(parsePhoneRecording("x"), null);
});

test("marks and typed lines become notes lines in time order", () => {
  const rec = parsePhoneRecording(raw)!;
  const lines = noteLines(rec, at => `00:${String(Math.floor(at / 1000)).padStart(2, "0")}`, "Marked");
  assert.deepEqual(lines, [
    "- [00:01] Marked",
    "- [00:01] Ask Laurent about the quota",
    "- [00:02] Marked: budget decision",
  ]);
});

test("lines already in the notes are not written twice", () => {
  assert.equal(withLines("", ["- [09:00] a"]), "- [09:00] a");
  assert.equal(
    withLines("- [08:00] mine\n", ["- [09:00] a", "- [09:01] b"]),
    "- [08:00] mine\n- [09:00] a\n- [09:01] b",
  );
  assert.equal(
    withLines("- [08:00] mine\n- [09:00] a", ["- [09:00] a", "- [09:01] b"]),
    "- [08:00] mine\n- [09:00] a\n- [09:01] b",
  );
});

test("a recording without a meeting is a meeting of its own; the calendar's wins when it knows it", () => {
  const rec = parsePhoneRecording(raw)!;
  const own = meetingOf(rec, undefined, time => `Meeting ${time}`);
  assert.equal(own.id, `now@${Math.floor(rec.started / 1000)}`);
  assert.equal(own.feed, "now");
  assert.match(own.title, /^Meeting /);
  assert.equal(own.start, new Date(rec.started).toISOString());
  const told = parsePhoneRecording({
    ...raw,
    meeting: { id: "a@1", title: "Sprint review", start: "2026-12-06T13:30:00.000Z", end: "2026-12-06T14:00:00.000Z" },
  })!;
  assert.equal(meetingOf(told, undefined, () => "x").title, "Sprint review");
  assert.equal(meetingOf(told, undefined, () => "x").id, "a@1");
  const cal = { ...own, id: "a@1", title: "From the calendar" };
  assert.equal(
    meetingOf(told, cal, () => "x"),
    cal,
  );
});
