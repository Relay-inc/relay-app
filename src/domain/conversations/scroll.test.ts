import { test } from "node:test";
import assert from "node:assert/strict";
import { stickAfterScroll } from "./scroll.ts";

const at = (top: number) => ({ top, height: 2000, client: 800 });

test("near the bottom sticks, also after being unstuck", () => {
  assert.equal(stickAfterScroll(false, at(1150), 900), true);
});
test("a move up away from the bottom unsticks", () => {
  assert.equal(stickAfterScroll(true, at(600), 1200), false);
});
test("growth under a log at the bottom keeps following (no move up)", () => {
  assert.equal(stickAfterScroll(true, at(1000), 1000), true);
});
test("far from the bottom without moving up stays as it was", () => {
  assert.equal(stickAfterScroll(false, at(100), 100), false);
});
