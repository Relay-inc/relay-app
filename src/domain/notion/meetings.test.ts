import { test } from "node:test";
import assert from "node:assert/strict";
import { autoFields, meetingParent, pickedFields, rowProperties, type Schema } from "./meetings.ts";

const page = (id: string, workspace = "w1") => ({ id, kind: "page" as const, title: id, workspace });
const db = (id: string, workspace = "w1") => ({ id, kind: "data_source" as const, title: id, workspace });

test("a project's database wins, then the meetings target with a relation to the project's page, then the page", () => {
  assert.deepEqual(meetingParent(db("p"), db("m")), { parent: db("p"), relateTo: null });
  assert.deepEqual(meetingParent(page("p"), db("m")), { parent: db("m"), relateTo: page("p") });
  assert.deepEqual(meetingParent(page("p", "w2"), db("m")), { parent: db("m"), relateTo: null }, "other workspace");
  assert.deepEqual(
    meetingParent(page("p"), page("m")),
    { parent: page("m"), relateTo: null },
    "a page has no relations",
  );
  assert.deepEqual(meetingParent(null, db("m")), { parent: db("m"), relateTo: null });
  assert.deepEqual(meetingParent(page("p"), null), { parent: page("p"), relateTo: null });
  assert.equal(meetingParent(null, null), null);
});

const schema: Schema = {
  Name: { type: "title" },
  When: { type: "date" },
  Client: { type: "relation", relation: { data_source_id: "aaaa-bbbb" } },
  Team: { type: "relation", relation: { data_source_id: "cccc" } },
  Attendees: { type: "rich_text" },
  Notes: { type: "rich_text" },
  Tags: { type: "multi_select" },
};

test("fields are picked from the schema unless Settings picked them", () => {
  assert.deepEqual(autoFields(schema, "aaaabbbb"), { date: "When", relation: "Client", attendees: "Attendees" });
  assert.deepEqual(autoFields(schema, null).relation, null, "no project page, no relation");
  assert.equal(autoFields({ ...schema, Due: { type: "date" } }, null).date, null, "two dates: no guess");
  assert.deepEqual(pickedFields(schema, { relation: "Team", attendees: null }, "aaaabbbb"), {
    date: "When",
    relation: "Team",
    attendees: null,
  });
  assert.equal(pickedFields(schema, { date: "Gone" }).date, null, "a pick no longer in the schema fills nothing");
  assert.equal(pickedFields(schema, { attendees: "Tags" }).attendees, "Tags");
});

test("a row gets the meeting's date, the project page and the attendees", () => {
  const meeting = {
    start: "2026-10-01T07:34:00Z",
    end: "2026-10-01T08:04:00Z",
    people: [
      { name: "Sofie Claes", email: "sofie@example.com" },
      { name: "", email: "qa@northwind.example" },
    ],
  };
  const fields = { date: "When", relation: "Client", attendees: "Attendees" };
  assert.deepEqual(rowProperties(schema, fields, meeting, page("p")), {
    When: { date: { start: meeting.start, end: meeting.end } },
    Client: { relation: [{ id: "p" }] },
    Attendees: { rich_text: [{ text: { content: "Sofie Claes, qa@northwind.example" } }] },
  });
  assert.deepEqual(rowProperties(schema, { ...fields, attendees: "Tags" }, meeting, null), {
    When: { date: { start: meeting.start, end: meeting.end } },
    Tags: { multi_select: [{ name: "Sofie Claes" }, { name: "qa@northwind.example" }] },
  });
  assert.deepEqual(rowProperties(schema, { date: null, relation: null, attendees: null }, meeting, page("p")), {});
});
