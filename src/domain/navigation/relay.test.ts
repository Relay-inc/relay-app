import { test } from "node:test";
import assert from "node:assert/strict";
import {
  changeable,
  folderFor,
  foundPages,
  listPages,
  movedTo,
  pageFor,
  pageLinks,
  pageName,
  pageVersions,
} from "./relay.ts";

const root = "/Vault";
const paths = ["Home.md", "Clients/Bluebird/Plan.md", "Clients/Bluebird/Notes/Kickoff.md", "System/rules/style.md"];
const page = (path: string) => pageFor({ path }, paths, root);

test("a page is one the workspace lists, by its path in it or the whole path", () => {
  assert.equal(page("Home.md"), "Home.md");
  assert.equal(page("Home"), "Home.md");
  assert.equal(page("./Clients//Bluebird/./Plan.md"), "Clients/Bluebird/Plan.md");
  assert.equal(page("/Vault/Clients/Bluebird/Plan.md"), "Clients/Bluebird/Plan.md");
  assert.throws(() => page("/Other/Home.md"), /not in this workspace/);
  assert.throws(() => page("Clients/../Home.md"), /not in this workspace/);
  assert.throws(() => page("Plan.md"), /no page/);
  assert.throws(() => page(""), /path is empty/);
});

test("a folder has pages in it", () => {
  const folder = (folder?: string) => folderFor({ folder }, paths, root);
  assert.equal(folder(), undefined);
  assert.equal(folder("/"), "");
  assert.equal(folder("/Vault"), "");
  assert.equal(folder("Clients/Bluebird/"), "Clients/Bluebird");
  assert.throws(() => folder("Clients/Blue"), /no folder/);
  assert.throws(() => folder("/Other"), /not in this workspace/);
});

test("a move gives a page a path in the workspace, never among the pages it runs on", () => {
  const to = (to: string) => movedTo({ to }, "Clients/Bluebird/Plan.md", root);
  assert.equal(to("Archive/"), "Archive/Plan.md");
  assert.equal(to("Clients/Bluebird/Plan 2027"), "Clients/Bluebird/Plan 2027.md");
  assert.equal(to("/Vault/Plan.md"), "Plan.md");
  assert.throws(() => to("Clients/./Bluebird/Plan.md"), /there already/);
  assert.throws(() => to("../Plan.md"), /not in this workspace/);
  for (const system of ["System/x.md", "system/x.md", "././System/x.md", "claude.md", "resources/templates/"])
    assert.throws(() => to(system), /the workspace runs on/);
  assert.throws(() => changeable("System/rules/style.md"), /the workspace runs on/);
  assert.equal(pageName({ name: "Plan.md" }), "Plan");
  assert.throws(() => pageName({ name: "a/b" }), /not a path/);
  assert.throws(() => pageName({ name: ".hidden" }), /not a path/);
});

test("pages are listed newest first, by type, folder and what they are about", () => {
  const row = (p: string, k: string, at: number, props = {}) => ({ p, k, at, props });
  const rows = [
    row("Home.md", "", 1),
    row("Clients/Bluebird/Plan.md", "Document", 2, { about: ["Portal"] }),
    row("Clients/Bluebird/Notes/Kickoff.md", "Meeting", 3, { with: ["Sofie Claes"], about: ["Portal"] }),
    row("System/rules/style.md", "", 4),
  ];
  const list = (args: Record<string, unknown>, folder?: string) =>
    listPages(rows, args, folder, root).pages.map(p => p.path.split("/").pop());
  assert.deepEqual(list({}), ["Kickoff.md", "Plan.md", "Home.md"]);
  assert.deepEqual(list({ type: "meeting" }), ["Kickoff.md"]);
  assert.deepEqual(list({ linked: "portal" }), ["Kickoff.md", "Plan.md"]);
  assert.deepEqual(list({ linked: "[[Sofie Claes]]" }), ["Kickoff.md"]);
  assert.deepEqual(list({}, "Clients/Bluebird/Notes"), ["Kickoff.md"]);
  const one = listPages(rows, { limit: "1" }, undefined, root);
  assert.deepEqual([one.total, one.pages.length, one.pages[0].changed], [3, 1, "1970-01-01T00:00:03.000Z"]);
});

test("search, links and history say what matched, and a version's text only when asked", () => {
  const hit = { line: 4, before: "the ", hit: "launch", after: " plan" };
  const found = foundPages({ names: [], content: [{ path: "Home.md", title: "Home", ...hit }] }, root);
  assert.deepEqual(found.by_text, [{ path: "Home.md", title: "Home", line: 4, text: "the launch plan" }]);
  const links = pageLinks({
    backlinks: [{ p: "Home.md", t: "Home", k: "", f: "about", ...hit }],
    mentions: [],
    related: [{ p: "A.md", t: "A", k: "" }],
  });
  assert.deepEqual(links.linked_from[0].property, "about");
  assert.deepEqual(links.related, [{ path: "A.md", title: "A" }]);
  const versions = [
    { key: "2", author: "Sofie Claes", at: 2000, text: "new", added: 1, removed: 0 },
    { key: "1", author: "Tom Willems", at: 1000, text: "old" },
  ];
  assert.ok(!JSON.stringify(pageVersions(versions, {})).includes("old"));
  assert.equal((pageVersions(versions, { version: "1" }) as { text: string }).text, "old");
  assert.throws(() => pageVersions(versions, { version: "3" }), /no version/);
});
