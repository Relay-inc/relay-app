import test from "node:test";
import assert from "node:assert/strict";
import { fewAtOnce } from "./few-at-once.ts";

test("never more than max at once, the last asked first, and one that is gone is skipped", async () => {
  const run = fewAtOnce(2);
  const started: number[] = [];
  let running = 0;
  let most = 0;
  const task = (n: number) => async () => {
    started.push(n);
    most = Math.max(most, ++running);
    await new Promise(resolve => setTimeout(resolve, 1));
    running--;
    if (n === 1) throw new Error("failed");
    return n;
  };
  const all = await Promise.allSettled([1, 2, 3, 4, 5, 6].map(n => run(task(n), () => n === 4)));
  assert.equal(most, 2);
  assert.deepEqual(started, [1, 2, 6, 5, 3]);
  assert.deepEqual(
    all.map(one => (one.status === "fulfilled" ? one.value : (one.reason as Error).message)),
    ["failed", 2, 3, "gone", 5, 6],
  );
  // every place is free again, after a failure too
  assert.deepEqual(await Promise.all([run(task(7)), run(task(8))]), [7, 8]);
});
