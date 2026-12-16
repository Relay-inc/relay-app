import { test } from "node:test";
import assert from "node:assert/strict";
import { linkOf, widgetCounts, widgetMeeting } from "./widget.ts";
import type { PhoneMeeting, PhoneToday } from "./today.ts";
import type { Row } from "./rules.ts";
import type { Pending } from "../conversations/types.ts";

const row = (key: string, waits: boolean, busy: boolean): Row => ({ key, title: key, waits, busy });
const card = (project: string, at?: number) =>
  ({ id: project + at, project, tool_name: "Bash", input: {}, at }) as Pending;

test("a conversation that waits is not also counted as working", () => {
  const rows = [row("a", true, true), row("b", false, true), row("c", false, false)];
  assert.deepEqual(widgetCounts(rows, [card("a", 1), card("x", 2)]), { needs: 2, working: 1, key: null });
});

test("one waiting card names its conversation, none or several do not", () => {
  assert.equal(widgetCounts([], [card("a")]).key, "a");
  assert.equal(widgetCounts([], []).key, null);
  assert.equal(widgetCounts([], [card("a"), card("b")]).key, null);
});

test("a conversation closed from the list is not counted", () => {
  const rows = [row("a", true, true), row("b", false, true)];
  assert.deepEqual(widgetCounts(rows, [card("a")], ["a", "b"]), { needs: 0, working: 0, key: null });
});

test("links: a conversation (decoded), Now, Capture; anything else is none", () => {
  assert.deepEqual(linkOf("relay://conversation/c%3Amup1"), { to: "conversation", key: "c:mup1" });
  assert.deepEqual(linkOf("relay://now"), { to: "now" });
  assert.deepEqual(linkOf("relay://capture"), { to: "capture" });
  assert.deepEqual(linkOf("relay://capture/"), { to: "capture" });
  assert.deepEqual(linkOf("relay://voice"), { to: "voice" });
  assert.equal(linkOf("relay://conversation/"), null);
  assert.equal(linkOf("relay://capture/x"), null);
  assert.equal(linkOf("https://example.com"), null);
});

const NOW = Date.parse("2026-12-07T10:00:00Z");
const at = (min: number) => new Date(NOW + min * 60000).toISOString();
const meeting = (id: string, from: number, to: number) =>
  ({ id, title: id, start: at(from), end: at(to), stage: "upcoming" }) as PhoneMeeting;
const day = (...meetings: PhoneMeeting[]) =>
  ({ today: "2026-12-07", days: [{ date: "2026-12-07", meetings }], reminders: [], activity: null }) as PhoneToday;

test("next meeting: the earliest one that has not ended, one that runs counts", () => {
  const today = day(meeting("past", -90, -30), meeting("later", 120, 150), meeting("running", -10, 20));
  assert.deepEqual(widgetMeeting(today, NOW), {
    id: "running",
    title: "running",
    start: NOW - 600000,
    end: NOW + 1200000,
  });
  assert.equal(widgetMeeting(day(meeting("past", -90, -30), meeting("later", 120, 150)), NOW)?.id, "later");
});

test("next meeting: none that day, or more than 24 hours away, is none", () => {
  assert.equal(widgetMeeting(day(), NOW), null);
  assert.equal(widgetMeeting(day(meeting("past", -90, -30)), NOW), null);
  assert.equal(widgetMeeting(day(meeting("tomorrow", 25 * 60, 26 * 60)), NOW), null);
  assert.equal(widgetMeeting(day(meeting("edge", 24 * 60, 25 * 60)), NOW)?.id, "edge");
});

test("link: record a meeting by its ref (decoded); without one it is none", () => {
  assert.deepEqual(linkOf("relay://record?meeting=ev%2F1%20a"), { to: "record", meeting: "ev/1 a" });
  assert.equal(linkOf("relay://record"), null);
  assert.equal(linkOf("relay://record?meeting="), null);
});
