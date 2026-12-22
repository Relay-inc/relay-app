import { test } from "node:test";
import assert from "node:assert/strict";
import { asksToApprove, locksAfter } from "./lock.ts";

const NOW = 1_000_000_000;

test("approving asks in approve mode, once a minute, and while the mode is not known", () => {
  assert.equal(asksToApprove("approve", 0, NOW), true);
  assert.equal(asksToApprove("approve", NOW - 59_000, NOW), false);
  assert.equal(asksToApprove("approve", NOW - 60_000, NOW), true);
  assert.equal(asksToApprove("approve", NOW + 5_000, NOW), true, "the clock was set back");
  assert.equal(asksToApprove(null, NOW, NOW), true);
  assert.equal(asksToApprove("off", 0, NOW), false);
  assert.equal(asksToApprove("app", 0, NOW), false, "the app itself was unlocked");
});

test("the whole app locks after a minute away", () => {
  assert.equal(locksAfter("app", NOW - 59_000, NOW), false);
  assert.equal(locksAfter("app", NOW - 60_000, NOW), true);
  assert.equal(locksAfter("app", NOW + 5_000, NOW), true, "the clock was set back");
  assert.equal(locksAfter("app", 0, NOW), false);
  assert.equal(locksAfter("approve", NOW - 600_000, NOW), false);
});
