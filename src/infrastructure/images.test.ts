import assert from "node:assert/strict";
import { test } from "node:test";
import { bytesOf } from "./images.ts";

test("base64 becomes the bytes it stands for", () => {
  assert.deepEqual([...bytesOf(btoa("\x00\x7f\x80\xff"))], [0, 127, 128, 255]);
  assert.equal(bytesOf("").length, 0);
});
