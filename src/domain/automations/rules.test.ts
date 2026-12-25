import { test } from "node:test";
import assert from "node:assert/strict";
import {
  byProject,
  configOf,
  counts,
  missingThere,
  newAutomation,
  problem,
  removed,
  saved,
  triggerWords,
} from "./rules.ts";
import type { Listed } from "./types";

const t = (key: string, params: Record<string, string | number> = {}) => `${key}(${Object.values(params).join(",")})`;
const listed = (name: string, project: string, over: Partial<Listed> = {}): Listed => ({
  ...newAutomation(0),
  id: name,
  name,
  prompt: "p",
  project,
  next: null,
  runs: [],
  ...over,
});

test("a trigger in words: presets at their time, weekly on its day, cron as written", () => {
  assert.equal(triggerWords({ kind: "weekdays", time: "09:00" }, t), "auto.when.weekdays(09:00)");
  assert.equal(triggerWords({ kind: "hourly", time: "00:15" }, t), "auto.when.hourly(15)");
  assert.equal(triggerWords({ kind: "weekly", time: "07:00", day: 1 }, t, "en"), "auto.when.weekly(Monday,07:00)");
  assert.equal(triggerWords({ kind: "weekly", time: "07:00", day: 0 }, t, "en"), "auto.when.weekly(Sunday,07:00)");
  assert.equal(triggerWords({ kind: "cron", time: "", cron: "0 3 * * *" }, t), "auto.when.cron(0 3 * * *)");
});

test("the sheet saves only a named automation with a project, a prompt, a valid time and a grace", () => {
  const a = { ...newAutomation(0), name: "Triage", prompt: "Look" };
  assert.equal(problem(a, "Acme"), null);
  assert.equal(problem({ ...a, name: " " }, "Acme"), "auto.err.name");
  assert.equal(problem(a, ""), "auto.err.project");
  assert.equal(problem({ ...a, prompt: "" }, "Acme"), "auto.err.prompt");
  assert.equal(problem({ ...a, trigger: { kind: "daily", time: "9:00" } }, "Acme"), "auto.err.when");
  assert.equal(problem({ ...a, trigger: { kind: "daily", time: "24:00" } }, "Acme"), "auto.err.when");
  assert.equal(problem({ ...a, trigger: { kind: "cron", time: "", cron: "" } }, "Acme"), "auto.err.when");
  assert.equal(problem({ ...a, grace: -1 }, "Acme"), "auto.err.grace");
  assert.deepEqual(
    [a.on, a.permissions, a.grace, a.trigger.kind],
    [true, "ask", 60, "weekdays"],
    "Ask and an hour by default",
  );
});

test("an event: in words, with a repo and its own word, and no time", () => {
  const a = { ...newAutomation(0), name: "Red", prompt: "Look", repo: "/code/shop" };
  const red = { kind: "workflow-failed", time: "", branch: "develop" } as const;
  assert.equal(triggerWords(red, t), "auto.when.workflow-failed(develop,)");
  assert.equal(problem({ ...a, trigger: red }, "Acme"), null);
  assert.equal(problem({ ...a, trigger: red, repo: "" }, "Acme"), "auto.err.repo");
  assert.equal(problem({ ...a, trigger: { ...red, branch: " " } }, "Acme"), "auto.err.branch");
  assert.equal(problem({ ...a, trigger: { kind: "issue-labeled", time: "" } }, "Acme"), "auto.err.label");
  assert.equal(problem({ ...a, trigger: { kind: "review-requested", time: "" } }, "Acme"), null);
});

test("what a prompt needs that a server has not: mail, boards and gh, by whole words", () => {
  const needs = (prompt: string, precheck = "") => missingThere({ prompt, precheck });
  assert.deepEqual(needs("Go through my inbox and the Trello board"), ["auto.need.mail", "auto.need.tracker"]);
  assert.deepEqual(needs("Look", "gh issue list | grep ."), ["auto.need.gh"]);
  assert.deepEqual(needs("Update the emailer's tests and a productively named file"), []);
});

test("the header counts the ones whose last run needs you and the ones on", () => {
  const run = (result: Listed["runs"][number]["result"]) => ({ at: 1, result, summary: "", worker: null, ended: null });
  const list = [
    listed("a", "P", { runs: [run("needs-you"), run("found")] }),
    listed("b", "P", { runs: [run("found"), run("needs-you")] }),
    listed("c", "P", { on: false }),
  ];
  assert.deepEqual(counts(list), { need: 1, on: 2 });
});

test("per project by name; saving moves an automation between projects, removing drops an empty project", () => {
  const groups = byProject([listed("z", "B"), listed("y", "A"), listed("x", "B")]);
  assert.deepEqual(
    groups.map(([p, l]) => [p, l.map(a => a.name)]),
    [
      ["A", ["y"]],
      ["B", ["x", "z"]],
    ],
  );
  const a = configOf(listed("x", "A"));
  assert.equal("runs" in a || "project" in a, false);
  const map = saved({ A: [a] }, "B", { ...a, name: "x2" });
  assert.deepEqual(Object.keys(map), ["B"]);
  assert.equal(map.B[0].name, "x2");
  assert.deepEqual(removed(map, "x"), {});
});
