import { test } from "node:test";
import assert from "node:assert/strict";
import {
  earText,
  freshRecap,
  heardChoice,
  isStopWord,
  pressAction,
  questionAloud,
  lastReply,
  sayable,
  spokenDone,
  turnReply,
  turnsDone,
} from "./voice-mode.ts";

test("the reply is the agent's text after the user's last message", () => {
  const items = [
    { kind: "me", text: "first" },
    { kind: "ai", text: "old answer" },
    { kind: "me", text: "second" },
    { kind: "tool", text: "Read" },
    { kind: "ai", text: "Looking." },
    { kind: "ai", text: "Done." },
  ] as const;
  assert.equal(lastReply([...items]), "Looking.\n\nDone.");
  assert.equal(lastReply([]), "");
});

test("markdown is read without code, tables, link targets or marks", () => {
  const md =
    "## Result\n\nPR **328** is open: [link](https://x)\n\n```sh\nrm -rf /\n```\n| a | b |\n|---|---|\n- `main` is green\n- see [[Spardex|the note]]";
  assert.equal(sayable(md), "Result. PR 328 is open: link. main is green. see the note.");
});

test("the spoken part stops at whole sentences near the limit", () => {
  const long = "One two three. ".repeat(40);
  const ear = earText(long, 60);
  assert.ok(ear.length <= 60, ear);
  assert.match(ear, /three\.$/);
  assert.equal(earText("Short answer."), "Short answer.");
  // one endless sentence is cut at a word, with an ellipsis
  const run = earText("word ".repeat(200), 50);
  assert.ok(run.endsWith("…") && run.length <= 51, run);
});

test("a spoken message is over after a quiet stretch with words", () => {
  assert.equal(spokenDone("", 5000), false);
  assert.equal(spokenDone("hello", 800), false);
  assert.equal(spokenDone("hello", 1600), true);
});

test("stop words end voice mode, a sentence with stop in it does not", () => {
  for (const word of ["stop", "Stop.", "stop voice mode", "klaar", "Stoppen"])
    assert.equal(isStopWord(word), true, word);
  assert.equal(isStopWord("stop the deploy"), false);
});

test("the turn's recap is read when it is new since the message was sent", () => {
  const recap = { detail: "PR 328 is open, CI running", needs: "Review the PR" };
  assert.equal(freshRecap(recap, ""), "PR 328 is open, CI running. Review the PR.");
  // the same detail as before sending: the turn wrote none (yet), even with its needs cleared since
  assert.equal(freshRecap({ ...recap, needs: "" }, "PR 328 is open, CI running"), "");
  assert.equal(freshRecap({ detail: "Done.", needs: "" }, "x"), "Done.");
  assert.equal(freshRecap(undefined, ""), "");
});

test("a tap sends while listening and talks otherwise, next repeats", () => {
  assert.equal(pressAction("play", "listening"), "send");
  assert.equal(pressAction("play", "speaking"), "talk");
  assert.equal(pressAction("play", "working"), "talk");
  assert.equal(pressAction("next", "working"), "repeat");
  assert.equal(pressAction("previous", "listening"), "");
});

test("a turn's reply is what the agent said between the turn ends before and after it", () => {
  const items = [
    { kind: "ai", text: "Nothing waits." },
    { kind: "done", text: "1s" },
    { kind: "ai", text: "Nothing waits." },
    { kind: "done", text: "1s" },
    { kind: "ai", text: "Half" },
  ] as const;
  assert.equal(turnsDone([...items]), 2);
  assert.equal(turnReply([...items], 0), "Nothing waits.");
  assert.equal(turnReply([...items], 1), "Nothing waits.");
  assert.equal(turnReply([...items], 2), "", "a turn still running has no reply yet");
  assert.equal(turnsDone([...items, { kind: "err", text: "overloaded" }]), 3, "a failed turn ended too");
});

const meeting = { question: "Create a note?", options: [{ label: "Yes, create note" }, { label: "No note" }] };
const kinds = {
  question: "Which?",
  multiSelect: true,
  options: [{ label: "Bugs" }, { label: "Security" }, { label: "Speed" }],
};

test("a question is read with its options numbered", () => {
  const say = { option: (n: number, label: string) => `${n}: ${label}.`, other: "Or say your own answer." };
  assert.equal(questionAloud(meeting, say), "Create a note? 1: Yes, create note. 2: No note. Or say your own answer.");
});

test("an option is picked by its number, in English or Dutch", () => {
  assert.deepEqual(heardChoice("Two", meeting), { picked: ["No note"], other: "" });
  assert.deepEqual(heardChoice("option 1 please", meeting), { picked: ["Yes, create note"], other: "" });
  assert.deepEqual(heardChoice("De tweede.", meeting), { picked: ["No note"], other: "" });
  assert.deepEqual(heardChoice("één", meeting), { picked: ["Yes, create note"], other: "" });
  // a number past the options is no pick: it is the answer in its own words
  assert.deepEqual(heardChoice("three", meeting), { picked: [], other: "three" });
});

test("an option is picked by its label, also within a longer answer", () => {
  assert.deepEqual(heardChoice("no note", meeting), { picked: ["No note"], other: "" });
  assert.deepEqual(heardChoice("Yes create note please", meeting), { picked: ["Yes, create note"], other: "" });
});

test("a multi-select takes several options, a single select only one", () => {
  assert.deepEqual(heardChoice("one and three", kinds), { picked: ["Bugs", "Speed"], other: "" });
  assert.deepEqual(heardChoice("security en bugs", kinds), { picked: ["Bugs", "Security"], other: "" });
  assert.deepEqual(heardChoice("one and two", meeting), { picked: [], other: "one and two" });
});

test("anything else is the answer in its own words; silence or 'repeat' asks again", () => {
  assert.deepEqual(heardChoice("Only on Mondays", meeting), { picked: [], other: "Only on Mondays" });
  assert.deepEqual(heardChoice("een andere aanpak", meeting), { picked: [], other: "een andere aanpak" });
  assert.equal(heardChoice("  ", meeting), null);
  assert.equal(heardChoice("Repeat that", meeting), null);
  assert.equal(heardChoice("nog eens", meeting), null);
});
