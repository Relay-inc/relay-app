import { test } from "node:test";
import assert from "node:assert/strict";
import { boardOfLink, parseLink, unhandled } from "./deep-links.ts";

test("an ask link only carries the text for Cmd-K", () => {
  assert.deepEqual(parseLink("relay://ask?q=%20Hoe%20staat%20Relay%3F%20"), { kind: "ask", text: "Hoe staat Relay?" });
  assert.deepEqual(parseLink("relay://ask"), { kind: "ask", text: "" });
});

test("an open link names the project to look for", () =>
  assert.deepEqual(parseLink("relay://open?q=orchard"), { kind: "open", query: "orchard" }));

test("a meeting link carries the meeting as the calendar feeds would", () => {
  const link = parseLink(
    "relay://meeting?do=prep&uid=abc%40google.com&start=1793520000&end=1793523600&title=Design%20review&with=Ann%20%3Cann%40example.com%3E&with=bob%40example.com",
  );
  assert.deepEqual(link, {
    kind: "meeting",
    act: "prep",
    meeting: {
      id: "abc@google.com@1793520000",
      feed: "link",
      title: "Design review",
      start: "2026-11-01T08:00:00.000Z",
      end: "2026-11-01T09:00:00.000Z",
      location: "",
      join: "",
      organizer: "",
      people: [
        { name: "Ann", email: "ann@example.com" },
        { name: "", email: "bob@example.com" },
      ],
    },
  });
  assert.equal(parseLink("relay://meeting?do=send&uid=a&start=1"), null);
  assert.equal(parseLink("relay://meeting?do=prep&start=1"), null);
});

test("a join link is told apart, whatever it carries", () => {
  assert.deepEqual(parseLink(`relay://join?server=134.98.141.248:47800&team&fp=${"a".repeat(64)}`), { kind: "join" });
  assert.deepEqual(parseLink("relay://join?server=[fd00::2]:47800&fp=x&code=y"), { kind: "join" });
});

test("other links do nothing", () => {
  assert.equal(parseLink("relay://send?q=x"), null);
  assert.equal(parseLink("https://ask?q=x"), null);
  assert.equal(parseLink("not a url"), null);
});

test("a reload does not handle the launch link again", () => {
  assert.deepEqual(unhandled(["relay://ask?q=a"], ["relay://ask?q=a"]), []);
  assert.deepEqual(unhandled(["relay://ask?q=a"], []), ["relay://ask?q=a"]);
});

test("a ticket link names the tracker and the task, the project is optional", () => {
  assert.deepEqual(parseLink("relay://ticket?provider=productive&id=123&project=9"), {
    kind: "ticket",
    provider: "productive",
    id: "123",
    project: "9",
  });
  assert.deepEqual(parseLink("relay://ticket?provider=productive&id=123"), {
    kind: "ticket",
    provider: "productive",
    id: "123",
    project: undefined,
  });
  assert.equal(parseLink("relay://ticket?provider=productive"), null);
  assert.equal(parseLink("relay://ticket?id=1"), null);
});

test("a ticket link opens over a linked board of its tracker, the named project first", () => {
  const boards = {
    Orchard: { provider: "productive", project: "8", board: "b1" },
    Harbor: { provider: "productive", project: "9", board: "b2" },
    Shop: { provider: "trello", project: "", board: "t1" },
  };
  assert.equal(boardOfLink(boards, { provider: "productive", project: "9" })?.board, "b2");
  assert.equal(boardOfLink(boards, { provider: "productive" })?.board, "b1");
  assert.equal(boardOfLink(boards, { provider: "productive", project: "7" }), undefined);
  assert.equal(boardOfLink(boards, { provider: "linear" }), undefined);
  assert.equal(boardOfLink(undefined, { provider: "productive" }), undefined);
});
