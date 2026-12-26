import { test } from "node:test";
import assert from "node:assert/strict";
import {
  QUOTE,
  cleanNotes,
  hhmm,
  pointsIn,
  serviceOf,
  tasksIn,
  toggleTask,
  isEmptyStamp,
  longDay,
  markLine,
  newMeetingNote,
  notesIn,
  othersLabel,
  parseNotes,
  quoteLine,
  embedLines,
  stamp,
  stepOf,
  withNotes,
} from "./meeting-view.ts";
import { eventOf, meetingLanguage, notionOf, withLanguage, withNotion } from "./rules.ts";
import { meetingOf, isView } from "../navigation/views.ts";
import { workKey } from "../navigation/keys.ts";
import type { Meeting } from "./types";

const meeting: Meeting = {
  id: "abc@100",
  feed: "me@example.com",
  title: "Northwind sync",
  start: "2026-11-04T09:30:00+01:00",
  end: "2026-11-04T10:00:00+01:00",
  location: "",
  join: "",
  organizer: "",
  people: [{ name: "Tom Willems", email: "tom@northwind.example" }],
};
const apply = (line: string, c: { from: number; to: number; insert: string }) =>
  line.slice(0, c.from) + c.insert + line.slice(c.to);

test("the step follows the stage: recording is Live, recorded or summarised is Wrap-up, else the briefing", () => {
  assert.equal(stepOf("planned", false), "briefing");
  assert.equal(stepOf("briefed", false), "briefing");
  assert.equal(stepOf("live", false), "live");
  assert.equal(stepOf("live", true), "live");
  assert.equal(stepOf("briefed", true), "wrapup");
  assert.equal(stepOf("wrapped", false), "wrapup");
});

test("a meeting key is a view and names its meeting", () => {
  const key = workKey("meeting", "abc@100");
  assert.equal(meetingOf(key), "abc@100");
  assert.ok(isView(key));
  assert.equal(meetingOf("__wait"), "");
  assert.equal(meetingOf(workKey("review", "x")), "");
});

test("Others carries the name in a 1:1 only", () => {
  assert.equal(othersLabel(meeting.people, "Others"), "Tom Willems");
  assert.equal(othersLabel([{ name: "", email: "a@b.c" }], "Others"), "a@b.c");
  assert.equal(othersLabel([...meeting.people, { name: "Sofie", email: "s@example.com" }], "Others"), "Others");
  assert.equal(othersLabel([], "Others"), "Others");
});

test("a marker goes in after the time, a different one replaces it, the same one comes out", () => {
  assert.equal(
    apply("- [09:38] Post the agenda", markLine("- [09:38] Post the agenda", "action", "10:00")),
    "- [09:38] ! Post the agenda",
  );
  const marked = "- [09:38] ! Post the agenda";
  assert.equal(apply(marked, markLine(marked, "decision", "10:00")), "- [09:38] = Post the agenda");
  assert.equal(apply(marked, markLine(marked, "action", "10:00")), "- [09:38] Post the agenda");
  assert.equal(apply("- [09:40] ?", markLine("- [09:40] ?", "question", "10:00")), "- [09:40] ");
  assert.equal(apply("- [09:40] a ? b", markLine("- [09:40] a ? b", "question", "10:00")), "- [09:40] ? a ? b");
});

test("a line without a time gets one with the marker", () => {
  assert.equal(apply("", markLine("", "question", "10:01")), "- [10:01] ? ");
  assert.equal(apply("loose text", markLine("loose text", "action", "10:01")), "- [10:01] ! loose text");
  assert.equal(apply("- a list item", markLine("- a list item", "decision", "10:01")), "- [10:01] = a list item");
});

test("the notes parse into time, marker and text; lines without a time are left out", () => {
  const notes = [
    "- [09:31] Demo went fine",
    "- [09:33] = Simulator in sprint 24",
    "- [09:38] ! Post the agenda",
    "- [09:40] ? Who takes the audit?",
    "loose line",
    '- [09:50] > "quoted"',
    "- [09:51] !",
  ].join("\n");
  assert.deepEqual(parseNotes(notes), [
    { time: "09:31", marker: null, text: "Demo went fine" },
    { time: "09:33", marker: "decision", text: "Simulator in sprint 24" },
    { time: "09:38", marker: "action", text: "Post the agenda" },
    { time: "09:40", marker: "question", text: "Who takes the audit?" },
    { time: "09:50", marker: null, text: '> "quoted"' },
    { time: "09:51", marker: "action", text: "" },
  ]);
});

test("a quote is a notes line, on one line, with who said it", () => {
  assert.equal(quoteLine("09:44", "Tom", " Zaterdag\n de vijftiende "), '- [09:44] > Tom: "Zaterdag de vijftiende"');
  assert.equal(quoteLine("09:44", "", "x"), '- [09:44] > "x"');
  assert.equal(quoteLine("09:44", 'A "B": C', "x"), '- [09:44] > A B C: "x"');
  assert.equal(parseNotes(quoteLine("09:44", "Me", "x"))[0].time, "09:44");
  assert.equal(QUOTE.exec('> Tom: "x"')?.[1], "Tom");
  assert.equal(QUOTE.exec('> "x"')?.[1], undefined);
});

test("the clock time of a line is the machine's, 24 hours", () => {
  assert.equal(hhmm(new Date(2026, 10, 4, 9, 5)), "09:05");
  assert.equal(hhmm(new Date(2026, 10, 4, 21, 43)), "21:43");
});

const briefing =
  "**Goal:** x\n- [ ] not mine\n\n## My points\n- [x] done one\n- [ ] open one\n\n## Threads\n- [ ] other";
test("the tasks of a briefing, and the ones under My points", () => {
  assert.deepEqual(
    tasksIn(briefing).map(t => [t.n, t.done, t.section]),
    [
      [0, false, ""],
      [1, true, "My points"],
      [2, false, "My points"],
      [3, false, "Threads"],
    ],
  );
  assert.deepEqual(
    pointsIn(briefing).map(t => t.text),
    ["done one", "open one"],
  );
  assert.deepEqual(pointsIn("- [ ] loose"), []);
});

test("ticking a task changes that checkbox only", () => {
  assert.equal(toggleTask(briefing, 2), briefing.replace("- [ ] open one", "- [x] open one"));
  assert.equal(toggleTask(briefing, 1), briefing.replace("- [x] done one", "- [ ] done one"));
  assert.equal(toggleTask(toggleTask(briefing, 3), 3), briefing);
  assert.equal(toggleTask(briefing, 9), briefing);
});

test("the service a join link goes to", () => {
  assert.equal(serviceOf("https://meet.google.com/abc"), "Meet");
  assert.equal(serviceOf("https://acme.zoom.us/j/1"), "Zoom");
  assert.equal(serviceOf("https://teams.microsoft.com/l/x"), "Teams");
});

test("lines that hold only a time are not written", () => {
  assert.ok(isEmptyStamp(stamp("09:38")));
  assert.ok(isEmptyStamp("- [09:38] ! "));
  assert.ok(!isEmptyStamp("- [09:38] a"));
  assert.equal(cleanNotes("- [09:31] a\n- [09:32] \n- [09:33] = b\n- [09:34] "), "- [09:31] a\n- [09:33] = b");
});

const note = "---\ntype: Meeting\n---\n# T\n\n## Briefing\nGoal\n\n## Notes\n- [09:31] a\n\n## Summary\nDone\n";
test("only the notes section is read and replaced", () => {
  assert.equal(notesIn(note), "- [09:31] a");
  assert.equal(notesIn("# T\n## Summary\nx\n"), null);
  assert.equal(
    withNotes(note, "- [09:31] a\n- [09:35] ! b"),
    "---\ntype: Meeting\n---\n# T\n\n## Briefing\nGoal\n\n## Notes\n- [09:31] a\n- [09:35] ! b\n\n## Summary\nDone\n",
  );
  // the rest is byte-identical: put the same notes back
  assert.equal(withNotes(note, notesIn(note)!), note);
  assert.equal(withNotes("# T\n\n## Notes\n- x\n", "- y"), "# T\n\n## Notes\n- y\n");
});

test("a heading in the notes becomes a smaller one, so what was written reads back whole", () => {
  const note = "# Sync\n\n## Notes\n\n## Summary\nDone.\n";
  const written = withNotes(note, "- [09:30] hello\n## Agenda\n# Plan\n- one");
  assert.equal(notesIn(written), "- [09:30] hello\n### Agenda\n### Plan\n- one");
  assert.ok(written.endsWith("\n\n## Summary\nDone.\n"));
  assert.equal(withNotes(written, notesIn(written)!), written, "saving again changes nothing");
});

test("what is in a code fence stays as it is and does not end the notes", () => {
  const note = "# Sync\n\n## Notes\n\n## Summary\nDone.\n";
  const code = "- [09:30] ```sh\n# install\n## Summary\n```\nafter";
  const written = withNotes(note, code);
  assert.equal(notesIn(written), code);
  assert.ok(written.endsWith("\n\n## Summary\nDone.\n"));
  // one still being typed is closed, so it does not swallow the summary
  const open = withNotes(note, "~~~\n# install");
  assert.equal(notesIn(open), "~~~\n# install\n~~~");
  assert.ok(open.endsWith("\n\n## Summary\nDone.\n"));
  // a lone fence an older note was left with holds nothing
  assert.equal(notesIn("## Notes\n```\ntext\n\n## Summary\nDone.\n"), "```\ntext");
});

test("a note without the section gets one before the summary, else at the end", () => {
  assert.equal(withNotes("# T\n\n## Summary\nS\n", "- [09:31] a"), "# T\n\n## Notes\n- [09:31] a\n\n## Summary\nS\n");
  assert.equal(withNotes("# T\n\n## Briefing\nG\n", "- [09:31] a"), "# T\n\n## Briefing\nG\n\n## Notes\n- [09:31] a\n");
});

test("the language is set in the frontmatter only, or taken out", () => {
  const text = '---\ntype: Meeting\nevent: "abc@100"\n---\n# T\nlanguage: x\n';
  assert.equal(withLanguage(text, "nl"), '---\ntype: Meeting\nevent: "abc@100"\nlanguage: nl\n---\n# T\nlanguage: x\n');
  assert.equal(withLanguage(withLanguage(text, "nl"), "fr"), withLanguage(text, "fr"));
  assert.equal(withLanguage(withLanguage(text, "nl"), ""), text);
  assert.equal(meetingLanguage(withLanguage(text, "nl"), "auto"), "nl");
  assert.equal(withLanguage("no frontmatter\n", "nl"), "no frontmatter\n");
});

test("a day reads as the vault writes it", () => {
  assert.equal(longDay("2026-10-02"), "Friday October 2nd, 2026");
  assert.equal(longDay("2026-11-04"), "Wednesday November 4th, 2026");
  assert.equal(longDay("2026-11-11"), "Wednesday November 11th, 2026");
  assert.equal(longDay("2026-11-23"), "Monday November 23rd, 2026");
});

test("a new meeting note has the vault's shape and keeps its event id", () => {
  const text = newMeetingNote(meeting, "Northwind sync", "2026-11-04", "Europe/Brussels");
  assert.equal(
    text,
    '---\ntype: Meeting\ncontext:\ndate: 2026-11-04\nevent: "abc@100"\nwith:\n  - "Tom Willems"\ncreated: 2026-11-04\n---\n\n# Northwind sync\n[[2026-11-04|Wednesday November 4th, 2026]]\n\n## Notes\n',
  );
  assert.equal(eventOf(text), "abc@100");
  assert.equal(notesIn(text), "");
  const alone = newMeetingNote({ ...meeting, people: [] }, "Now", "2026-11-04", "Europe/Brussels");
  assert.ok(alone.includes("\nwith:\ncreated:"));
  // a name with quotes stays one plain string
  const odd = newMeetingNote({ ...meeting, people: [{ name: 'Al "B": C', email: "a@b.c" }] }, "T", "2026-11-04");
  assert.ok(odd.includes('  - "Al \\"B\\": C"'));
  // the project the meeting is about, as a link
  const about = newMeetingNote(meeting, "Northwind sync", "2026-11-04", "Europe/Brussels", "Northwind");
  assert.ok(about.includes('event: "abc@100"\nabout: "[[Northwind]]"\nwith:'));
  // and its context, so the vault's views by context find the note
  const ctx = newMeetingNote(meeting, "Northwind sync", "2026-11-04", "Europe/Brussels", "Northwind", "Acme");
  assert.ok(ctx.startsWith('---\ntype: Meeting\ncontext: "[[Acme]]"\ndate: 2026-11-04\n'));
});

test("a published summary's Notion page is kept in the frontmatter", () => {
  const text = '---\ntype: Meeting\nevent: "abc@100"\n---\n# T\nnotion: x\n';
  const once = withNotion(text, "https://app.notion.com/p/0b1d2e3f4a5b6c7d8e9f001122334450");
  assert.equal(
    once,
    '---\ntype: Meeting\nevent: "abc@100"\nnotion: "https://app.notion.com/p/0b1d2e3f4a5b6c7d8e9f001122334450"\n---\n# T\nnotion: x\n',
  );
  assert.equal(notionOf(once), "https://app.notion.com/p/0b1d2e3f4a5b6c7d8e9f001122334450");
  assert.equal(notionOf(text), null);
  assert.equal(withNotion(once, "https://app.notion.com/p/y"), withNotion(text, "https://app.notion.com/p/y"));
});

test("pasted files become notes lines of their own, each with the time", () => {
  assert.equal(embedLines("10:02", ["Pasted image 1.png"]), "- [10:02] ![[Pasted image 1.png]]");
  assert.equal(embedLines("10:02", ["a.png", "b.pdf"]), "- [10:02] ![[a.png]]\n- [10:02] ![[b.pdf]]");
});
