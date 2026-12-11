import { test } from "node:test";
import assert from "node:assert/strict";
import { atSpot, insertDictated, liveDone, type LiveSpot } from "./dictation.ts";

test("dictated text gets a space where it would touch a word", () => {
  assert.deepEqual(insertDictated("", 0, 0, "Hallo"), { value: "Hallo", cursor: 5 });
  assert.deepEqual(insertDictated("Hallo", 5, 5, "Sofie"), { value: "Hallo Sofie", cursor: 11 });
  assert.deepEqual(insertDictated("Hallo ", 6, 6, "Sofie"), { value: "Hallo Sofie", cursor: 11 });
  assert.deepEqual(insertDictated("ab", 1, 1, "x"), { value: "a x b", cursor: 3 });
  assert.deepEqual(insertDictated("a old b", 2, 5, "new"), { value: "a new b", cursor: 5 });
});

test("live text grows in its spot and the final text replaces it", () => {
  const spot: LiveSpot = { value: "Mail Sofie:  thanks", start: 12, end: 12, shown: "Mail Sofie:  thanks" };
  // the words so far, as they come
  const first = atSpot(spot, spot.shown, "de facturen")!;
  assert.equal(first.value, "Mail Sofie: de facturen thanks");
  spot.shown = first.value;
  const more = atSpot(spot, spot.shown, "de facturen van maart zijn")!;
  assert.equal(more.value, "Mail Sofie: de facturen van maart zijn thanks");
  spot.shown = more.value;
  // released: the offline text, which differs, takes the place of the tentative words
  assert.deepEqual(liveDone(spot, spot.shown, "de facturen van maart zijn", "De facturen van maart zijn klaar."), {
    value: "Mail Sofie: De facturen van maart zijn klaar. thanks",
    cursor: 45,
  });
  // nothing said in the end: the live words go again
  assert.deepEqual(atSpot(spot, spot.shown, ""), { value: "Mail Sofie:  thanks", cursor: 12 });
});

test("typing during live text leaves the field alone until the end, which replaces the live words where they stand", () => {
  const spot: LiveSpot = { value: "", start: 0, end: 0, shown: "Tom Willems belt" };
  const typed = "Tom Willems belt (Northwind)";
  assert.equal(atSpot(spot, typed, "Tom Willems belt morgen"), null);
  assert.deepEqual(liveDone(spot, typed, "Tom Willems belt", "Tom Willems belt morgen."), {
    value: "Tom Willems belt morgen. (Northwind)",
    cursor: 24,
  });
  // the live words are gone too: the caller inserts as without live text
  assert.equal(liveDone(spot, "something else", "Tom Willems belt", "Tom Willems belt morgen."), null);
});
