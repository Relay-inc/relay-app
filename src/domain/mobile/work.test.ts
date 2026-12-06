import { test } from "node:test";
import assert from "node:assert/strict";
import {
  canMerge,
  capDiff,
  checksOf,
  fraction,
  prOf,
  projectIn,
  shortPr,
  summaryOf,
  waitingIn,
  type Work,
} from "./work.ts";

test("checks split into the scanners and the rest", () => {
  const ok = { status: "COMPLETED", conclusion: "SUCCESS" };
  assert.deepEqual(
    checksOf([
      { name: "build", ...ok },
      { name: "Aikido security", ...ok },
    ]),
    { ci: "passed", security: "passed" },
  );
  assert.deepEqual(
    checksOf([
      { name: "build", status: "COMPLETED", conclusion: "FAILURE" },
      { name: "CodeQL", status: "IN_PROGRESS" },
    ]),
    {
      ci: "failed",
      security: "running",
    },
  );
  // a status context carries its name as `context`
  assert.equal(checksOf([{ context: "snyk/test", state: "FAILURE" }]).security, "failed");
  assert.deepEqual(checksOf(null), { ci: "none", security: "none" });
});

test("merge needs green checks, no scanner red or running, no draft, no conflict", () => {
  const base = { ci: "passed", security: "none", draft: false, conflicts: false } as const;
  assert.equal(canMerge(base), true);
  assert.equal(canMerge({ ...base, security: "passed" }), true);
  for (const bad of [
    { ci: "running" },
    { ci: "failed" },
    { ci: "none" },
    { security: "failed" },
    { security: "running" },
    { draft: true },
    { conflicts: true },
  ])
    assert.equal(canMerge({ ...base, ...bad } as typeof base), false, JSON.stringify(bad));
});

test("patches are cut at a line end, per file and per PR, and the files at 40", () => {
  const patch = Array.from({ length: 2000 }, (_, i) => `+line ${i}`).join("\n");
  const [one] = capDiff([{ path: "a", additions: 2000, deletions: 0, patch }]);
  assert.equal(one.cut, true);
  assert.ok(one.patch.length <= 12_000 && one.patch.split("\n").every(l => /^\+line \d+$/.test(l)), "whole lines only");
  const many = capDiff(Array.from({ length: 50 }, (_, i) => ({ path: `f${i}`, additions: 1, deletions: 0, patch })));
  assert.equal(many.length, 40);
  assert.ok(many.reduce((n, f) => n + f.patch.length, 0) <= 90_000);
  assert.equal(many[39].patch, "", "nothing left of the PR's room for the last ones");
  assert.deepEqual(capDiff([{ path: "x", additions: 0, deletions: 0 }]), [
    { path: "x", additions: 0, deletions: 0, patch: "", cut: false },
  ]);
});

test("a PR url is its repo and number, nothing else is", () => {
  assert.deepEqual(prOf("https://github.com/acme/web/pull/31"), { repo: "acme/web", number: 31 });
  assert.equal(prOf("https://example.com/acme/web/pull/31"), null);
});

test("the summary is the agent's, else the description before the ticket line", () => {
  assert.equal(summaryOf(" Did it. ", "x"), "Did it.");
  assert.equal(summaryOf("", "Planted trees.\n\nTicket: https://t/7\n\nChecks passed"), "Planted trees.");
});

const project = (name: string, need: number) =>
  ({ project: name, name, need: Array.from({ length: need }, () => ({})) }) as unknown as Work["projects"][number];
test("the picked pipeline, else the first; the badge counts needs and PRs", () => {
  const work = { projects: [project("A", 2), project("B", 1)], prs: [{}, {}] } as unknown as Work;
  assert.equal(projectIn(work, "B")?.name, "B");
  assert.equal(projectIn(work, "gone")?.name, "A");
  assert.equal(projectIn(null, "A"), undefined);
  assert.equal(waitingIn(work), 5);
  assert.equal(waitingIn(null), 0);
  assert.equal(fraction({ done: 1, total: 4 }), 0.25);
  assert.equal(fraction({ done: 9, total: 4 }), 1);
  assert.equal(fraction({ done: 0, total: 0 }), 0);
  assert.equal(shortPr({ repo: "acme/web", number: 7 }), "web #7");
});
