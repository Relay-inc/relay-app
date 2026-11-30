import { test } from "node:test";
import assert from "node:assert/strict";
import { refsOf, titleOf } from "./rules.ts";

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
