import { test } from "node:test";
import assert from "node:assert/strict";
import { worker as kind } from "./worker.ts";
import { NOW, at, flags, snap, words } from "./fixtures.ts";
import type { Worker } from "../../orchestrator/types";
import type { EntryOf } from "./types.ts";

const worker = (key: string, over: Partial<Worker> = {}): Worker => ({
  key,
  project: "Acme",
  title: `Run ${key}`,
  task: "Look for failed builds",
  repo: null,
  worktree: null,
  branch: null,
  state: "blocked",
  at: at(8),
  ended: at(9),
  report: null,
  destination: "waiting",
  ...over,
});

test("a kept run that waits on the user is an item, the coordinator's and the pipeline's workers are not", () => {
  const entries = kind.entries(
    snap({
      workers: [
        worker("c:orch-w-1"),
        worker("c:orch-w-2", { state: "failed" }),
        worker("c:orch-w-3", {
          state: "done",
          report: { status: "nothing", summary: "", questions: null, diff: null, flags: [] },
        }),
        worker("c:orch-w-4", { destination: null }),
        worker("c:orch-w-5", { destination: null, ticket: { number: "3" } }),
      ],
      chats: { "c:orch-w-1": { label: "Run", project: "Acme", projectLabel: "Acme" } },
    }),
    words,
    NOW,
  );
  assert.deepEqual(
    entries.map(e => e.id),
    [`worker:c:orch-w-1:${at(9)}`, `worker:c:orch-w-2:${at(9)}`],
  );
  assert.deepEqual(
    entries.map(e => [e.where, e.why, e.tone, e.project, e.at]),
    [
      ["Acme", "orch.state.blocked", "soon", "Acme", at(9)],
      [entries[1].where, "orch.state.failed", "late", "Acme", at(9)],
    ],
  );
});

test("Enter opens the worker, Backspace hides this end of it", () => {
  const [draft] = kind.entries(snap({ workers: [worker("c:orch-w-1")] }), words, NOW);
  const set = kind.actions(draft as EntryOf<"worker">, flags, words);
  assert.deepEqual(
    set.acts.map(a => a.id),
    ["open", "hide"],
  );
  assert.equal(set.acts[set.primary!].id, "open");
  assert.equal(set.acts[set.secondary!].id, "hide");
});
