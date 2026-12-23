import { test } from "node:test";
import assert from "node:assert/strict";
import { audioFile, dayOf, dayView, entryFor, fromMail, slotFor, snoozeDays, timeView, type Day } from "./relay.ts";

const at = Date.parse("2026-10-05T09:00:00Z");
const entry = (id: string, subject: object, title = id) =>
  ({ id, kind: id.split(":")[0], title, where: "w", why: "y", project: null, status: "", est: 15, subject }) as never;
const slots = [{ key: "s1", start: at, end: at + 3_600_000 }] as Day["slots"];
const day: Day = {
  now: at,
  queue: [
    entry("reminder:1", { type: "reminder" }, "Call Tom Willems"),
    entry("mail:7", { type: "mail", mail: { id: "7", account: "work" } }, "Invoice question"),
    entry("ask:1", { type: "ask", chat: "c:mail" }, "Reply to the invoice?"),
  ],
  slots,
  placed: { "reminder:1": { slot: "s1", start: at, end: at + 900_000 } as never },
  owed: [],
  snoozed: [{ id: "chat:c:mail", title: "About the invoice", until: "2026-10-09" }],
  done: [{ id: "ask:gone", title: "An old question", reopen: true }],
};
const mailChat = (key: string) => key === "c:mail";

test("an item about a mail comes without its words, wherever it is in the day", () => {
  const text = JSON.stringify(dayView(day, mailChat, p => p));
  assert.ok(text.includes("Call Tom Willems"));
  for (const words of ["Invoice question", "Reply to the invoice", "About the invoice", "An old question"])
    assert.ok(!text.includes(words), words);
  const [reminder, mail] = dayView(day, mailChat, p => p).queue;
  assert.equal(reminder.slot, "s1");
  assert.deepEqual([mail.title, "mail_id" in mail && mail.mail_id, mail.slot], [null, "7", "tomorrow"]);
  assert.equal(fromMail("ask:2", mailChat, { type: "ask", chat: "c:other" } as never), false);
});

test("an agent puts away or plans an item, never one an agent waits on", () => {
  assert.equal(entryFor(day.queue, { id: "reminder:1" }).title, "Call Tom Willems");
  assert.throws(() => entryFor(day.queue, { id: "ask:1" }), /only the user/);
  assert.throws(() => entryFor(day.queue, { id: "reminder:2" }), /no item/);
  assert.equal(slotFor(slots, { slot: "s1" }), "s1");
  assert.equal(slotFor(slots, { slot: "tomorrow" }), "tomorrow");
  assert.throws(() => slotFor(slots, { slot: "s2" }), /no slot/);
});

test("a snooze lasts until a real day within the year", () => {
  const days = (until?: string) => snoozeDays({ until }, "2026-10-05");
  assert.equal(days(), 7);
  assert.equal(days("2026-10-06"), 1);
  assert.equal(days("2026-11-02"), 28);
  for (const bad of ["2026-10-05", "2026-10-01", "2028-01-01", "2026-02-31", "tomorrow", "2026-1-1"])
    assert.throws(() => days(bad), /until is/, bad);
  assert.equal(dayOf({}, "2026-10-05"), "2026-10-05");
  assert.throws(() => dayOf({ date: "yesterday" }, "2026-10-05"), /YYYY-MM-DD/);
});

test("the day's time keeps the minutes of a conversation it may not name", () => {
  const lines = [{ project: "Harbor", minutes: 45, titles: ["Export", "About the invoice"] }];
  const view = timeView(
    "2026-10-05",
    lines,
    p => p,
    title => title === "Export",
  );
  assert.deepEqual(view, {
    date: "2026-10-05",
    minutes: 45,
    projects: [{ project: "Harbor", minutes: 45, conversations: ["Export"] }],
  });
});

test("an audio file is a whole path of a kind Relay reads", () => {
  const file = (path: string) => audioFile({ path }, ["m4a", "wav"]);
  assert.equal(file("/Users/demo/Call with Tom.M4A"), "/Users/demo/Call with Tom.M4A");
  for (const bad of ["call.m4a", "~/call.m4a", "/Users/demo/../x/call.m4a", "/Users/demo/notes.txt", "/Users/demo/m4a"])
    assert.throws(() => file(bad), undefined, bad);
});
