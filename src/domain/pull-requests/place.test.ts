import { test } from "node:test";
import assert from "node:assert/strict";
import { parsePatch } from "./diff.ts";
import { codeAt, placeAgain } from "./place.ts";

const before = parsePatch("@@ -1,3 +1,5 @@\n a\n+one\n+two\n+three\n b");
const at = { line: 3, side: "RIGHT" as const, code: codeAt(before, 3, "RIGHT") };

test("a comment follows its line when commits moved it", () => {
  assert.equal(at.code, "one\ntwo\nthree");
  assert.equal(placeAgain(before, at), 3);
  assert.equal(placeAgain(parsePatch("@@ -1,3 +1,7 @@\n a\n+x\n+y\n+one\n+two\n+three\n b"), at), 5);
});

test("a comment whose line changed, is gone or reads the same twice has no line", () => {
  assert.equal(placeAgain(parsePatch("@@ -1,3 +1,5 @@\n a\n+one\n+TWO\n+three\n b"), at), 0);
  assert.equal(placeAgain([], at), 0);
  const twice = "+one\n+two\n+three";
  assert.equal(placeAgain(parsePatch(`@@ -1,2 +1,10 @@\n+y\n+z\n${twice}\n a\n${twice}\n b`), at), 0);
});

test("a comment kept without its line's text stays on its number while the diff has it", () => {
  assert.equal(placeAgain(before, { line: 3, side: "RIGHT" }), 3);
  assert.equal(placeAgain(before, { line: 30, side: "RIGHT" }), 0);
});
