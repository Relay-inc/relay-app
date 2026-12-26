import { test } from "node:test";
import assert from "node:assert/strict";
import {
  briefingPoints,
  macOnline,
  nextMeeting,
  parseCommand,
  stageOf,
  wrapActions,
  type PhoneMeeting,
} from "./today.ts";

test("a command is checked: only the known kinds with their fields", () => {
  assert.deepEqual(parseCommand({ id: "a", kind: "done", reminder: "r1" }), { id: "a", kind: "done", reminder: "r1" });
  assert.equal(parseCommand({ id: "a", kind: "done" }), null);
  assert.equal(parseCommand({ id: "a", kind: "rm", path: "/" }), null);
  assert.equal(parseCommand({ kind: "done", reminder: "r1" }), null);
  assert.equal(parseCommand({ id: "a", kind: "fill", date: "tomorrow" }), null);
  assert.equal(parseCommand("done"), null);
});

test("a wrap-up keeps valid steps only, by index and route, never text", () => {
  const got = parseCommand({
    id: "w",
    kind: "wrapup",
    meeting: "m@1",
    mail: true,
    steps: [
      { index: 0, route: "reminder", due: "2026-12-08", text: "ignored" },
      { index: 1, route: "ticket", due: "soon" },
      { index: "2", route: "ticket" },
      { index: 3, route: "text" },
    ],
  });
  assert.deepEqual(got, {
    id: "w",
    kind: "wrapup",
    meeting: "m@1",
    steps: [
      { index: 0, route: "reminder", due: "2026-12-08" },
      { index: 1, route: "ticket" },
    ],
    mail: true,
  });
});

test("a meeting is recording, ended or upcoming by the clock", () => {
  const m = { id: "m", end: "2026-12-07T10:00:00Z" };
  assert.equal(stageOf(m, Date.parse("2026-12-07T09:00:00Z"), null), "upcoming");
  assert.equal(stageOf(m, Date.parse("2026-12-07T10:00:00Z"), null), "ended");
  assert.equal(stageOf(m, Date.parse("2026-12-07T09:00:00Z"), "m"), "recording");
});

test("the briefing's first points, without checkboxes or markdown", () => {
  const text =
    "Goal\n\n- [ ] Ask about the **budget**\n- [x] See [[Anna Peeters|Anna]]\n* [docs](http://x.y) ready?\nplain\n- d\n- e";
  assert.deepEqual(briefingPoints(text, 4), ["Ask about the budget", "See Anna", "docs ready?", "d"]);
  assert.deepEqual(briefingPoints(null), []);
});

test("the Mac is offline once its last publish is old", () => {
  assert.equal(macOnline(3), true);
  assert.equal(macOnline(60), false);
  assert.equal(macOnline(null), false);
});

test("the next meeting skips the ended ones, across days", () => {
  const m = (id: string, start: string, stage: PhoneMeeting["stage"]): PhoneMeeting => ({
    id,
    title: id,
    start,
    end: start,
    join: "",
    people: 2,
    stage,
    briefing: [],
    note: false,
    wrap: null,
  });
  const today = {
    today: "2026-12-07",
    days: [
      {
        date: "2026-12-07",
        meetings: [m("a", "2026-12-07T08:00:00Z", "ended"), m("b", "2026-12-07T12:00:00Z", "upcoming")],
      },
      { date: "2026-12-08", meetings: [m("c", "2026-12-08T08:00:00Z", "upcoming")] },
    ],
    reminders: [],
    activity: null,
  };
  const next = nextMeeting(today, Date.parse("2026-12-07T11:30:00Z"));
  assert.equal(next?.meeting.id, "b");
  assert.equal(next?.minutes, 30);
  assert.equal(nextMeeting({ ...today, days: [] }, 0), null);
});

test("a wrap-up sent again after a failure keeps what worked the first time", () => {
  const step = (key: string, ok: boolean) => ({ key, ok, text: "" });
  const results = [
    { id: "p2", ok: true, text: "", actions: [step("step:1", true)] },
    { id: "p1", ok: false, text: "", actions: [step("step:0", true), step("step:1", false)] },
    { id: "p9", ok: false, text: "", actions: [step("step:0", false)] },
  ];
  const ok = (ids: string[]) => [...wrapActions(results, ids).values()].filter(a => a.ok).map(a => a.key);
  assert.deepEqual(ok(["p1"]), ["step:0"]);
  assert.deepEqual(ok(["p1", "p2"]), ["step:0", "step:1"]);
});
