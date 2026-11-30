import { test } from "node:test";
import assert from "node:assert/strict";
import { newPage, pageIdOf, refsOf, titleKeyOf, titleOf, workspacesOf } from "./rules.ts";

test("a search answer reads as pages and databases with their titles", () => {
  const answer = {
    results: [
      {
        object: "page",
        id: "0b1d2e3f-4a5b-6c7d-8e9f-001122334450",
        properties: { Name: { type: "title", title: [{ plain_text: "Northwind " }, { plain_text: "Portal" }] } },
      },
      { object: "data_source", id: "0b1d2e3f4a5b6c7d8e9f001122334451", title: [{ plain_text: "Meetings" }] },
      { object: "page", id: "0b1d2e3f4a5b6c7d8e9f001122334452", properties: { title: { type: "title", title: [] } } },
      { object: "user", id: "x" },
      { object: "page" },
    ],
  };
  assert.deepEqual(refsOf(answer), [
    { id: "0b1d2e3f4a5b6c7d8e9f001122334450", kind: "page", title: "Northwind Portal" },
    { id: "0b1d2e3f4a5b6c7d8e9f001122334451", kind: "data_source", title: "Meetings" },
    { id: "0b1d2e3f4a5b6c7d8e9f001122334452", kind: "page", title: "Untitled" },
  ]);
  assert.deepEqual(refsOf(null), []);
  assert.equal(titleOf({ properties: { Status: { type: "select" } } }), "");
});

test("a new page goes under a page as its title, or in a database under its title property", () => {
  const page = { id: "0b1d2e3f4a5b6c7d8e9f001122334450", kind: "page" as const, title: "Northwind Portal" };
  assert.deepEqual(newPage(page, "ignored", "2026-09-30 Kickoff", "- Scope agreed"), {
    parent: { page_id: page.id },
    properties: { title: { title: [{ text: { content: "2026-09-30 Kickoff" } }] } },
    markdown: "- Scope agreed",
    markdown_version: "v2",
  });
  const db = { id: "0b1d2e3f4a5b6c7d8e9f001122334451", kind: "data_source" as const, title: "Meetings" };
  const body = newPage(db, "Meeting", "Kickoff", "x");
  assert.deepEqual(body.parent, { data_source_id: db.id });
  assert.deepEqual(Object.keys(body.properties), ["Meeting"]);
  assert.equal(newPage(page, "", "x".repeat(2500), "").properties.title.title[0].text.content.length, 2000);
  assert.equal(titleKeyOf({ properties: { Date: { type: "date" }, Meeting: { type: "title" } } }), "Meeting");
  assert.equal(titleKeyOf({ properties: {} }), null);
});

test("refs remember their workspace, and the config's workspaces are read safely", () => {
  const answer = { results: [{ object: "page", id: "0b1d2e3f4a5b6c7d8e9f001122334450", properties: {} }] };
  assert.equal(refsOf(answer, "ws1")[0].workspace, "ws1");
  assert.equal("workspace" in refsOf(answer)[0], false);
  assert.deepEqual(workspacesOf({ on: true, workspaces: [{ id: "a", name: "Acme" }, { id: 3 }, null] }), [
    { id: "a", name: "Acme" },
  ]);
  assert.deepEqual(workspacesOf(undefined), []);
});

test("a published page's id comes from its Notion link", () => {
  const id = "0b1d2e3f4a5b6c7d8e9f00112233446a";
  assert.equal(pageIdOf(`https://app.notion.com/p/${id}`), id);
  assert.equal(pageIdOf(`https://www.notion.so/acme/Kickoff-${id}?pvs=4`), id);
  assert.equal(pageIdOf("https://www.notion.so/acme/0b1d2e3f-4a5b-6c7d-8e9f-00112233446a"), id);
  for (const bad of ["", "https://evil.example/p/" + id, "http://notion.so/" + id, "https://app.notion.com/p/abc"])
    assert.equal(pageIdOf(bad), null, bad);
});
