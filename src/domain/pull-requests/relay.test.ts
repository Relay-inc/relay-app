import { test } from "node:test";
import assert from "node:assert/strict";
import { diffOf, listPrs, mergeStop, prFor, reviewOf, sameCommit } from "./relay.ts";
import type { PR, PrDetail, PRs } from "./types.ts";

const row = (repo: string, number: number, project: string | null): PR => ({
  repo,
  number,
  project,
  title: `PR ${number}`,
  url: `https://github.com/${repo}/pull/${number}`,
  draft: false,
  created: "",
  updated: "",
  author: "tom",
  review: null,
  ci: "SUCCESS",
});
const list: PRs = { mine: [row("bluebird/site", 3, null)], review: [row("northwind/portal", 412, "Portal")] };
const repos = { Portal: ["northwind/portal"] };

test("an agent reaches the pull requests of the projects' repos and the listed ones, no other", () => {
  assert.deepEqual(prFor({ repo: "Northwind/Portal", number: "9" }, repos, null), {
    repo: "Northwind/Portal",
    number: 9,
  });
  assert.equal(prFor({ repo: "bluebird/site", number: 3 }, repos, list).number, 3);
  assert.throws(() => prFor({ repo: "bluebird/site", number: 4 }, repos, list), /linked to no project/);
  assert.throws(() => prFor({ repo: "other/private", number: 1 }, repos, list), /linked to no project/);
  for (const bad of [
    { repo: "northwind", number: "1" },
    { repo: "northwind/portal", number: "0" },
    { repo: "northwind/portal", number: "1.5" },
    { repo: "northwind/portal/pulls", number: "1" },
  ])
    assert.throws(() => prFor(bad, repos, list), /owner\/name/);
  assert.deepEqual(
    listPrs(list, "Portal", p => p).waiting_for_your_review.map(p => p.number),
    [412],
  );
  assert.deepEqual(listPrs(list, "Portal", p => p).yours, []);
});

const pr = (more: Partial<PrDetail> = {}, conclusion = "SUCCESS", state = "SUCCESS") =>
  ({
    state: "OPEN",
    isDraft: false,
    mergeable: "MERGEABLE",
    headRefOid: "a".repeat(40),
    commits: {
      nodes: [{ commit: { statusCheckRollup: { state, contexts: { nodes: [{ name: "test", conclusion }] } } } }],
    },
    ...more,
  }) as PrDetail;

test("a merge needs an open pull request with green checks and no conflicts", () => {
  assert.equal(mergeStop(pr()), "");
  assert.match(mergeStop(pr({ state: "MERGED" })), /merged/);
  assert.match(mergeStop(pr({ state: undefined })), /not open/);
  assert.match(mergeStop(pr({ isDraft: true })), /draft/);
  assert.match(mergeStop(pr({ mergeable: "CONFLICTING" })), /conflicts/);
  assert.match(mergeStop(pr({}, "FAILURE")), /not all green/);
  assert.match(mergeStop(pr({ commits: null })), /not all green/);
  assert.match(mergeStop(pr({}, "SUCCESS", "FAILURE")), /not all green/, "a check past the first 50");
});

test("the user's yes counts for the commit their card showed", () => {
  const [now, before] = ["a".repeat(40), "b".repeat(40)];
  assert.equal(sameCommit({ check: true }, pr()), now);
  assert.equal(sameCommit({ check: false, shown: { commit: now } }, pr()), now);
  assert.throws(() => sameCommit({ check: false, shown: { commit: before } }, pr()), /changed since/);
  assert.throws(() => sameCommit({ check: false, shown: null }, pr()), /changed since/);
  assert.throws(() => sameCommit({ check: true }, pr({ headRefOid: undefined })), /did not say/);
});

const files = [
  { path: "src/a.ts", status: "modified", additions: 1, deletions: 1, patch: "@@ -4,2 +4,2 @@\n same\n-old\n+new" },
  { path: "logo.png", status: "added", additions: 0, deletions: 0, patch: null },
];
test("a review comments on lines of the diff only", () => {
  const made = reviewOf(
    {
      verdict: "comment",
      comments:
        '[{"path":"src/a.ts","line":5,"body":"Why?"},{"path":"src/a.ts","line":"5","side":"left","body":"Keep"}]',
    },
    files,
  );
  assert.deepEqual(
    made.comments.map(c => [c.line, c.side]),
    [
      [5, "RIGHT"],
      [5, "LEFT"],
    ],
  );
  assert.equal(reviewOf({ verdict: "approve" }, files).body, "");
  const no = (args: Record<string, unknown>, why: RegExp) => assert.throws(() => reviewOf(args, files), why);
  no({ verdict: "merge" }, /verdict is/);
  no({ verdict: "comment" }, /needs a body/);
  no({ verdict: "request_changes", comments: [{ path: "src/a.ts", line: 5, body: "x" }] }, /needs a body/);
  no({ verdict: "comment", comments: "not json" }, /JSON list/);
  no({ verdict: "comment", comments: '{"path":"src/a.ts"}' }, /JSON list/);
  no({ verdict: "comment", comments: [null] }, /needs a body/);
  no({ verdict: "comment", comments: [{ path: "src/a.ts", line: 9, body: "x" }] }, /not in the diff/);
  no({ verdict: "comment", comments: [{ path: "src/b.ts", line: 5, body: "x" }] }, /not in the diff/);
});

test("a diff says which patches it cut, and gives one file whole", () => {
  const long = { ...files[0], path: "long.ts", patch: Array(2000).fill("+a line of text").join("\n") };
  const all = diffOf([...files, long], {}) as { path: string; patch: string | null; cut: boolean }[];
  assert.deepEqual(
    all.map(f => [f.path, f.cut]),
    [
      ["src/a.ts", false],
      ["logo.png", false],
      ["long.ts", true],
    ],
  );
  assert.equal(diffOf([long], { path: "long.ts" }), long);
  assert.throws(() => diffOf(files, { path: "x" }), /does not change/);
});
