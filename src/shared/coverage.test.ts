import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

type Groups = Record<"has" | "needs" | "user" | "plumbing", Record<string, string[]>>;
const { has, needs, user, plumbing } = JSON.parse(readFileSync("commands/coverage.json", "utf8")) as Groups;

test("every function of the app is in one group of commands/coverage.json", () => {
  const list = /generate_handler!\[([^\]]*)\]/.exec(readFileSync("src-tauri/src/lib.rs", "utf8"))![1];
  const functions = list.split(",").flatMap(name => name.trim() || []);
  assert.ok(functions.length > 300);
  const listed = [has, needs, user, plumbing]
    .flatMap(group => Object.values(group).flat())
    .filter(name => !name.startsWith("ui:"));
  const missing = functions.filter(name => !listed.includes(name));
  assert.deepEqual(missing, [], "new functions: can an agent do them with `relay`? Add them to commands/coverage.json");
  assert.deepEqual(
    listed.filter(name => !functions.includes(name)),
    [],
    "no longer a function of the app",
  );
  assert.deepEqual(
    listed.filter((name, at) => listed.indexOf(name) !== at),
    [],
    "in two groups",
  );
});
