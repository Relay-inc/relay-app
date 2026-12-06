import { test } from "node:test";
import assert from "node:assert/strict";
import { canCapture, captureMessage, TARGETS } from "./capture.ts";

test("Start agent sends the words as they are, then the photos' paths", () => {
  assert.equal(captureMessage("agent", " check the export ", []), "check the export");
  assert.equal(
    captureMessage("agent", "what is this", ["/v/Attachments/Shared/1-a.jpg"]),
    "what is this\n\nPhotos from my phone, in the vault; look at them with your tools:\n- /v/Attachments/Shared/1-a.jpg",
  );
});

test("every other choice puts its instruction before the words", () => {
  for (const target of TARGETS.filter(t => t !== "agent")) {
    const message = captureMessage(target, "call Eva on Friday", ["/p1", "/p2"]);
    const [instruction, words, photos] = message.split("\n\n");
    assert.ok(instruction.length > 20, target);
    assert.equal(words, "call Eva on Friday");
    assert.match(photos, /^Photos from my phone.*\n- \/p1\n- \/p2$/s);
  }
  assert.match(captureMessage("inbox", "x", []), /^Save this as a note in the vault's Inbox/);
  assert.match(captureMessage("reminder", "x", []), /^Add this as a reminder\. If I say when/);
  assert.match(captureMessage("ticket", "x", []), /^Shape this into a ticket/);
});

test("photos alone are enough to send, blanks are not", () => {
  assert.equal(canCapture("  ", 0), false);
  assert.equal(canCapture("", 1), true);
  assert.equal(canCapture(" a ", 0), true);
});
