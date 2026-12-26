import { test } from "node:test";
import assert from "node:assert/strict";
import { agentBehind, agentsToUpdate, releasesSince } from "./updates.ts";

const release = (version: string) => ({ version, notes: "", date: null });

test("only the releases after this version count, a skipped one included", () => {
  const status = {
    version: "0.0.20",
    checked: 1,
    latest: "0.0.22",
    error: null,
    releases: ["0.0.22", "0.0.21", "0.0.20", "0.0.9"].map(release),
  };
  assert.deepEqual(
    releasesSince(status).map(r => r.version),
    ["0.0.22", "0.0.21"],
  );
  // the newest release has no installer for this system: its notes are not part of the update
  assert.deepEqual(
    releasesSince({ ...status, latest: "0.0.21" }).map(r => r.version),
    ["0.0.21"],
  );
});
test("an agent is behind only when both versions are known and npm's is newer", () => {
  const agent = { id: "codex", name: "Codex", on: true, command: null };
  assert.equal(agentBehind({ ...agent, installed: "0.160.0", latest: "0.162.1" }), true);
  assert.equal(agentBehind({ ...agent, installed: "0.162.1", latest: "0.162.1" }), false);
  assert.equal(agentBehind({ ...agent, installed: "", latest: "0.162.1" }), false);
  assert.equal(agentBehind({ ...agent, installed: null, latest: "0.162.1" }), false);
});
test("update all takes the agents that are behind and have a command", () => {
  const agent = { name: "A", on: true, installed: "1.0.0", latest: "1.1.0", command: "npm i -g a" };
  const list = [
    { ...agent, id: "a" },
    { ...agent, id: "b", command: null },
    { ...agent, id: "c", latest: "1.0.0" },
    { ...agent, id: "d", installed: null },
    { ...agent, id: "e" },
  ];
  assert.deepEqual(
    agentsToUpdate(list).map(a => a.id),
    ["a", "e"],
  );
});
