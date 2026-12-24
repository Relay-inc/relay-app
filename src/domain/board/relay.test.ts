import { test } from "node:test";
import assert from "node:assert/strict";
import {
  assignOf,
  boardFor,
  cardId,
  groupOf,
  internalOf,
  keptOut,
  labelOf,
  linkedBoards,
  pick,
  readBoard,
} from "./relay.ts";
import type { BoardProvider, Card, CardView } from "./types.ts";

const ref = { provider: "trello", project: "w1", board: "b1" };
const card = (id: string, column: string, more: Partial<Card> = {}): Card => ({
  id,
  title: `Card ${id}`,
  number: id,
  column,
  placement: Number(id),
  due: null,
  who: "",
  ...more,
});
const tracker = {
  id: "productive",
  groupings: [
    { id: "list", label: "x" },
    { id: "status", label: "y" },
  ],
} as unknown as BoardProvider;

test("a board goes by one name, else it is the project's own", () => {
  assert.deepEqual(boardFor({ board: "trello/w1/b1" }, undefined), ref);
  assert.deepEqual(boardFor({}, ref), ref);
  assert.throws(() => boardFor({}, undefined), /has no board/);
  for (const bad of ["trello/w1", "trello/w1/b1/x", "trello/../b1", "trello/w1/b1?x=1"])
    assert.throws(() => boardFor({ board: bad }, ref), /tracker\/project\/board/);
  assert.throws(() => cardId({ card: "1/../2" }), /the id/);
});

test("only the boards of the caller's workspace are its projects' own", () => {
  const snap = {
    vault: { vault: "/main" },
    projects: [{ name: "Portal", label: "The portal" }, { name: "Site", vault: "/shared" }, { name: "Loose" }],
  } as never;
  const boards = { Portal: ref, Site: { ...ref, board: "b2" } };
  assert.deepEqual(
    linkedBoards(snap, "", boards).map(l => l.project),
    ["The portal"],
  );
  assert.deepEqual(
    linkedBoards(snap, "/shared", boards).map(l => l.key),
    ["Site"],
  );
});

test("what the user keeps agents from in a tracker holds for its boards", () => {
  assert.equal(keptOut({}, "trello", "comment"), false);
  assert.equal(keptOut({ trello: "deny" }, "trello", "read"), true);
  assert.equal(keptOut({ trello: { access: false } }, "trello", "read"), true);
  assert.equal(keptOut({ trello: { comment: "deny" } }, "trello", "comment"), true);
  assert.equal(keptOut({ trello: { comment: "deny" } }, "trello", "move"), false);
  assert.equal(keptOut({ trello: { "*": "deny", comment: "ask" } }, "trello", "comment"), false);
  assert.equal(keptOut({ trello: { "*": "deny", comment: "ask" } }, "trello", "move"), true);
  assert.equal(keptOut({ linear: "deny" }, "trello", "read"), false);
});

test("a board is read by column, narrowed and cut, with how many there are", () => {
  const columns = [
    { id: "a", name: "To do", placement: 1 },
    { id: "b", name: "Doing", placement: 2 },
  ];
  const cards = [card("2", "a"), card("1", "a", { me: true, who: "Lena", whoName: "Lena Maes" }), card("3", "b")];
  const read = (args: Record<string, unknown>) =>
    readBoard(tracker, ref, "list", columns, cards, args).columns.map(c => [c.name, c.count, c.cards.map(x => x.card)]);
  assert.deepEqual(read({}), [
    ["To do", 2, ["1", "2"]],
    ["Doing", 1, ["3"]],
  ]);
  assert.deepEqual(read({ limit: "1" }), [
    ["To do", 2, ["1"]],
    ["Doing", 1, []],
  ]);
  assert.deepEqual(read({ column: "to do", who: "lena maes" }), [["To do", 1, ["1"]]]);
  assert.deepEqual(read({ who: "none", column: "a" }), [["To do", 1, ["2"]]]);
  assert.throws(() => read({ column: "Done" }), /no column 'Done': To do \(a\), Doing \(b\)/);
  assert.equal(groupOf(tracker, {}), "list");
  assert.throws(() => groupOf(tracker, { group: "folder" }), /list or status/);
});

test("a name two have needs the id", () => {
  const two = [
    { id: "1", name: "Tom" },
    { id: "2", name: "tom" },
  ];
  assert.throws(() => pick("person", two, "Tom"), /more than one person/);
  assert.equal(pick("person", two, "2").id, "2");
});

test("assigning, labels and who sees a comment", () => {
  const people = [
    { id: "p1", name: "Lena Maes" },
    { id: "p2", name: "Tom Willems" },
  ];
  const one = { people, assignee: people[0], labels: ["bug"], editLabels: true } as unknown as CardView;
  const many = { people, assignees: [people[0]], labels: [] } as unknown as CardView;
  assert.deepEqual(assignOf(one, { person: "tom willems" }), { action: "assignee", value: "p2", name: "Tom Willems" });
  assert.equal(assignOf(one, { person: "none" }).value, "");
  assert.equal(assignOf(one, { person: "Lena Maes", remove: "yes" }).value, "");
  assert.throws(() => assignOf(one, { person: "Tom Willems", remove: "yes" }), /not assigned/);
  assert.equal(assignOf(many, { person: "Tom Willems" }).action, "member-add");
  assert.equal(assignOf(many, { person: "p1", remove: "yes" }).action, "member-remove");
  assert.throws(() => assignOf(many, { person: "Tom Willems", remove: "yes" }), /no person/);
  assert.equal(labelOf(one, { label: "bug", remove: "yes" }).action, "label-remove");
  assert.throws(() => labelOf(one, { label: "bug" }), /it has it/);
  assert.throws(() => labelOf(many, { label: "bug" }), /does not change labels/);
  assert.equal(internalOf({}), true);
  assert.equal(internalOf({ internal: "no" }), false);
});
