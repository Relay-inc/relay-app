import { test } from "node:test";
import assert from "node:assert/strict";
import { linkOf, widgetCounts } from "./widget.ts";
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
  assert.equal(linkOf("relay://conversation/"), null);
  assert.equal(linkOf("relay://capture/x"), null);
  assert.equal(linkOf("https://example.com"), null);
});
