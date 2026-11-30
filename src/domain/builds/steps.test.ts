import { test } from "node:test";
import assert from "node:assert/strict";
import {
  buddyStateOf,
  clock,
  cloudStateOf,
  currentOf,
  reachedOf,
  rowsOf,
  secsOf,
  type Step,
  type StepState,
} from "./steps.ts";

const at = (s: number) => new Date(Date.UTC(2026, 0, 2, 10, 0, s)).toISOString();
const step = (name: string, state: StepState, from?: number, to?: number, waitFor: string[] = []): Step => ({
  id: name,
  name,
  state,
  started: from === undefined ? "" : at(from),
  finished: to === undefined ? "" : at(to),
  waitFor,
  mono: true,
});
const NOW = Date.parse(at(100));

test("statuses read as five states", () => {
  assert.equal(cloudStateOf("SUCCESS"), "done");
  assert.equal(cloudStateOf("WORKING"), "running");
  for (const s of ["FAILURE", "INTERNAL_ERROR", "TIMEOUT"]) assert.equal(cloudStateOf(s), "failed");
  for (const s of ["QUEUED", "PENDING", undefined]) assert.equal(cloudStateOf(s), "pending");
  for (const s of ["CANCELLED", "EXPIRED"]) assert.equal(cloudStateOf(s), "skipped");
  assert.equal(buddyStateOf("SUCCESSFUL"), "done");
  assert.equal(buddyStateOf("INPROGRESS"), "running");
  assert.equal(buddyStateOf("FAILED"), "failed");
  for (const s of ["ENQUEUED", "INITIAL", "WAITING_FOR_APPLY"]) assert.equal(buddyStateOf(s), "pending");
  for (const s of ["SKIPPED", "NOT_EXECUTED", "TERMINATED"]) assert.equal(buddyStateOf(s), "skipped");
});

test("durations count up while a step runs", () => {
  assert.equal(secsOf(at(0), at(38), NOW), 38);
  assert.equal(secsOf(at(40), "", NOW), 60);
  assert.equal(secsOf("", "", NOW), null);
  assert.equal(clock(187), "3:07");
  assert.equal(clock(38), "0:38");
  assert.equal(clock(3725), "1:02:05");
});

test("the current step is the running one, else the first waiting", () => {
  const steps = [step("a", "done", 0, 5), step("b", "running", 5), step("c", "pending")];
  assert.deepEqual(currentOf(steps), { n: 2, total: 3, step: steps[1] });
  assert.equal(currentOf([step("a", "done", 0, 5)]), null);
  assert.equal(currentOf([step("a", "done", 0, 5), step("b", "pending")])?.n, 2);
  assert.equal(reachedOf([step("a", "done", 0, 5), step("b", "failed", 5, 9), step("c", "pending")]), 2);
  assert.equal(reachedOf([]), 0);
});

test("steps after a failure did not run, and a pending step names what it waits on", () => {
  const failed = rowsOf([step("a", "done", 0, 5), step("b", "failed", 5, 9), step("c", "pending")], false, NOW);
  assert.deepEqual(
    failed.map(r => [r.state, r.notRun]),
    [
      ["done", false],
      ["failed", false],
      ["skipped", true],
    ],
  );
  const running = rowsOf(
    [step("test", "running", 0), step("docker", "pending", undefined, undefined, ["test", "lint"])],
    true,
    NOW,
  );
  assert.deepEqual(running[1].waits, ["test", "lint"]);
  assert.equal(running[0].secs, 100);
  assert.deepEqual(rowsOf([step("x", "pending", undefined, undefined, ["-"])], true, NOW)[0].waits, []);
  assert.equal(rowsOf([step("x", "pending")], false, NOW)[0].notRun, true, "a finished build leaves nothing pending");
});

test("steps that run side by side are grouped", () => {
  const steps = [
    step("install", "done", 0, 38),
    step("lint", "done", 38, 59, ["install"]),
    step("test", "running", 38, undefined, ["install"]),
    step("push", "pending"),
    step("a", "done", 0, 10),
    step("b", "done", 5, 12),
  ];
  assert.deepEqual(
    rowsOf(steps, true, NOW).map(r => r.group),
    [0, 1, 1, 0, 2, 2],
  );
});
