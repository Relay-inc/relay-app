import { test } from "node:test";
import assert from "node:assert/strict";
import { macDoesNotAnswer, notPaired, titleFor } from "./rules.ts";

test("only an unpaired phone is not paired", () => {
  assert.equal(notPaired("not paired yet"), true);
  assert.equal(notPaired("error sending request for url (https://server:7443): operation timed out"), false);
});

test("the Mac not answering is told from other errors", () => {
  assert.equal(macDoesNotAnswer("the Mac does not answer: is Relay open on it?"), true);
  assert.equal(macDoesNotAnswer("conversation is not running on the machine"), false);
});

test("a title never falls back to the key", () => {
  assert.equal(titleFor([null, "", "Push the fix"], "Conversation"), "Push the fix");
  assert.equal(titleFor([null, undefined, "  "], "Conversation"), "Conversation");
});
