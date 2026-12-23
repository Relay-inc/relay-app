import { test } from "node:test";
import assert from "node:assert/strict";
import { listProjects, newContext, newProject, newState, projectOf, readProject, reposOf } from "./relay.ts";
import type { Project, Snapshot } from "./types";

const project = (name: string, vault: string, context: string, extra: Partial<Project> = {}): Project => ({
  name,
  vault,
  context,
  state: "Active",
  last: "2026-12-01",
  summary: "",
  open: null,
  open_items: [],
  stand: null,
  aliases: [],
  ...extra,
});
const snap: Pick<Snapshot, "projects" | "vault" | "contexts"> = {
  vault: { vault: "/Own" } as Snapshot["vault"],
  projects: [
    project("Orchard", "/Own", "Bluebird Studio", { open: 2, open_items: ["Ship", "Test"], summary: "Login works" }),
    project("Harbor", "/Own", "Home", { state: "Paused" }),
    project("Beacon\u001f1a", "/Northwind", "Clients", { label: "Beacon" }),
  ],
  contexts: { "/Own": ["Bluebird Studio", "Empty"], "/Northwind": ["Clients"] },
};
const repos = { Orchard: ["acme/orchard"], "Beacon\u001f1a": ["acme/beacon"] };
const kinds = ["Product", "Initiative"];
const call = (args: Record<string, unknown> = {}, vault = "") => ({ vault, args });
const names = (args: Record<string, unknown>, vault = "") =>
  listProjects(snap, call(args, vault), repos, kinds).projects.map(p => p.name);

test("an agent lists and reads the projects of its own workspace only", () => {
  assert.deepEqual(names({}), ["Orchard", "Harbor"]);
  assert.deepEqual(names({}, "/Northwind"), ["Beacon"]);
  assert.deepEqual(names({ context: "home" }), ["Harbor"]);
  assert.deepEqual(names({ state: "active" }), ["Orchard"]);
  assert.throws(() => names({ context: "Clients" }), /no context 'Clients'/);
  const list = listProjects(snap, call(), repos, kinds);
  assert.deepEqual(list.contexts, ["Bluebird Studio", "Empty", "Home"]);
  assert.deepEqual(list.projects[0].repos, ["acme/orchard"]);
  const read = readProject(projectOf(snap, call({ project: "Orchard" })), repos, "/Own/Orchard.md");
  assert.deepEqual([read.open_items, read.left_off, read.note], [["Ship", "Test"], "Login works", "/Own/Orchard.md"]);
  assert.throws(() => projectOf(snap, call({ project: "Beacon" })), /no project/);
  assert.throws(() => projectOf(snap, call({ project: "-" })), /project names one/);
});

test("a new project goes in a context there is, under a name that is free", () => {
  assert.deepEqual(newProject(snap, call({ name: "Quay", context: "empty" }), kinds), {
    name: "Quay",
    context: "Empty",
    kind: "Product",
    state: "Active",
  });
  assert.throws(() => newProject(snap, call({ name: "Orchard", context: "Home" }), kinds), /already a project/);
  assert.throws(() => newProject(snap, call({ name: "Beacon", context: "Clients" }, "/Northwind"), kinds), /already/);
  assert.throws(() => newProject(snap, call({ name: "Quay", context: "Clients" }), kinds), /no context/);
  assert.throws(() => newProject(snap, call({ name: "Quay", context: "Home", kind: "Song" }), kinds), /no kind/);
  assert.equal(newContext(snap, call({ name: "Clients" })), "Clients");
  assert.throws(() => newContext(snap, call({ name: "home" })), /already there/);
});

test("a state is one there is and a change, repos are owner/repo", () => {
  const paused = projectOf(snap, call({ project: "Harbor" }));
  assert.equal(newState(paused, { state: "quiet" }), "Quiet");
  assert.throws(() => newState(paused, { state: "Paused" }), /already/);
  assert.throws(() => newState(paused, { state: "Done" }), /Active, Blocked, Quiet, Paused/);
  assert.deepEqual(reposOf({ repos: "https://github.com/Acme/Web.git, acme/api,acme/web" }), ["acme/web", "acme/api"]);
  assert.deepEqual(reposOf({ repos: "-" }), []);
  assert.throws(() => reposOf({ repos: "acme" }), /not owner\/repo: acme/);
  assert.throws(() => reposOf({ repos: "" }), /repos is empty/);
});
