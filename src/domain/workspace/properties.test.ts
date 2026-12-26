import { test } from "node:test";
import assert from "node:assert/strict";
import {
  frontmatterOf,
  moveProperty,
  readProperties,
  removeProperty,
  setProperty,
  typed,
  withFrontmatter,
  withLinks,
  withValue,
} from "./properties.ts";
import { SHIPPED } from "../types/registry.ts";

// the frontmatter of the vault's own templates and notes (keys only, no content)
const PRODUCT = `lastSync: Sun Apr 05 2026 22:21:55 GMT+0200 (Central European Summer Time)
type: Product
context:
parent:
priority:
product-status:
product-stage:
aliases:
tags:
cover:
archive: false
created: <% tp.date.now("YYYY-MM-DD") %>
modified:
cssclasses:`;
const MEETING = `type: Meeting
context:
about:
with:
aliases:
one-liner:
created: <% tp.date.now("YYYY-MM-DD") %>
modified:`;
const NOTE = `type: Product
context: "[[Personal]]"
parent:
product-status: Active
aliases:
  - "Relay"
  - "vault-app"
archive: false
created: 2026-10-01`;
// comments, unusual quoting, an inline list, a folded string and a nested map
const ODD = `# kept on top
title: 'It''s: odd'
status: "Active"   # trailing comment
tags: [a, "b c"]
summary: >
  folded
  text
# above meta
meta:
  nested: 1
done: no`;

const changed = (before: string, after: string) => {
  const a = before.split("\n");
  const b = after.split("\n");
  return { removed: a.filter(l => !b.includes(l)), added: b.filter(l => !a.includes(l)) };
};

test("setting one key rewrites only its line, in every fixture", () => {
  for (const yaml of [PRODUCT, MEETING, NOTE, ODD]) {
    const key = yaml.includes("\nstatus:") ? "status" : "context";
    const after = setProperty(yaml, key, "Blocked");
    assert.equal(after.split("\n").length, yaml.split("\n").length, yaml);
    const diff = changed(yaml, after);
    assert.equal(diff.added.length, 1, after);
    assert.equal(diff.added[0], `${key}: Blocked`);
  }
});

test("comments, quoting and untouched keys survive an edit elsewhere", () => {
  const after = setProperty(ODD, "done", true);
  assert.equal(after, ODD.replace("done: no", "done: true"));
});

test("a wikilink is written double-quoted, a new key goes at the end", () => {
  assert.equal(setProperty(NOTE, "about", "[[Northwind Portal]]"), NOTE + '\nabout: "[[Northwind Portal]]"');
  assert.equal(setProperty(NOTE, "context", "[[Bluebird]]"), NOTE.replace('"[[Personal]]"', '"[[Bluebird]]"'));
});

test("lists and empty values", () => {
  const list = setProperty(NOTE, "aliases", ["Relay", "Relay app"]);
  assert.match(list, /aliases:\n {2}- Relay\n {2}- Relay app\narchive: false/);
  assert.equal(setProperty(NOTE, "product-status", null), NOTE.replace("product-status: Active", "product-status:"));
  assert.equal(setProperty(NOTE, "aliases", []), NOTE.replace(/aliases:\n.*\n.*"vault-app"/, "aliases:"));
});

test("remove and move take a key's whole block and nothing else", () => {
  assert.equal(removeProperty(NOTE, "aliases"), NOTE.replace(/aliases:\n.*\n.*"vault-app"\n/, ""));
  const moved = moveProperty(NOTE, "aliases", "type");
  assert.ok(moved.startsWith('aliases:\n  - "Relay"\n  - "vault-app"\ntype: Product'));
  assert.equal(moved.length, NOTE.length);
  assert.ok(moveProperty(NOTE, "type", null).endsWith("created: 2026-10-01\ntype: Product"));
  // a comment above a key stays in place when the key moves
  assert.ok(moveProperty(ODD, "meta", "title").includes("# above meta\ndone: no"));
});

test("reading: kinds per value, unparseable YAML is not editable", () => {
  const rows = readProperties(NOTE)!;
  assert.deepEqual(
    rows.map(r => [r.key, r.kind]),
    [
      ["type", "text"],
      ["context", "link"],
      ["parent", "text"],
      ["product-status", "text"],
      ["aliases", "list"],
      ["archive", "check"],
      ["created", "date"],
    ],
  );
  assert.deepEqual(rows[4].value, ["Relay", "vault-app"]);
  assert.equal(readProperties(ODD)!.find(r => r.key === "meta")!.kind, "raw");
  // a hand-written line YAML refuses is that key's text; the other keys stay editable, and an edit quotes it
  const loose = "type: Document\ndescription: bills a client: monthly\nstatus: Active";
  assert.deepEqual(readProperties(loose)![1], { key: "description", value: "bills a client: monthly", kind: "text" });
  assert.equal(setProperty(loose, "status", "Blocked"), loose.replace("Active", "Blocked"));
  assert.equal(setProperty(loose, "description", "a: b"), loose.replace("bills a client: monthly", '"a: b"'));
  // something that is no key at all: not editable
  assert.equal(readProperties("  indented: first"), null);
  assert.equal(setProperty("  indented: first", "a", "x"), "  indented: first");
});

test("frontmatter in a head: read, replace, add when missing", () => {
  const head = `---\n${NOTE}\n---\n# Relay\n`;
  assert.equal(frontmatterOf(head), NOTE);
  assert.equal(withFrontmatter(head, "type: X"), "---\ntype: X\n---\n# Relay\n");
  assert.equal(withFrontmatter("# Relay\n", "type: X"), "---\ntype: X\n---\n# Relay\n");
  assert.equal(frontmatterOf("# Relay\n"), null);
});

test("the note's type gives its keys their editors: a select with its values, a value outside them kept", () => {
  const kinds = (yaml: string) =>
    typed(readProperties(yaml)!, SHIPPED).map(p => [p.key, p.kind, p.value, p.values?.join("|") ?? ""]);
  assert.deepEqual(kinds("type: Project\nstatus: Active\nlast:\npeople:\ncontext:\nphase:"), [
    ["type", "text", "Project", ""],
    ["status", "select", "Active", "Active|Blocked|Quiet|Paused|Closed"],
    ["last", "date", null, ""],
    ["people", "list", null, ""],
    ["context", "link", null, ""],
    ["phase", "text", null, ""],
  ]);
  // a value outside the list stays, as the select's value; a shape the field does not take keeps its own editor
  assert.deepEqual(kinds("type: project\nstatus: Someday\nlast: [a, b]"), [
    ["type", "text", "project", ""],
    ["status", "select", "Someday", "Active|Blocked|Quiet|Paused|Closed"],
    ["last", "list", ["a", "b"], ""],
  ]);
  // no type, or one the registry does not know: the editors come from the values
  assert.deepEqual(kinds("status: Active\nlast:"), [
    ["status", "text", "Active", ""],
    ["last", "text", null, ""],
  ]);
});

test("a note with Windows line endings keeps one frontmatter and its endings", () => {
  const note = "---\r\ntype: Meeting\r\nwith: Ann\r\n---\r\nBody\r\n";
  const yaml = frontmatterOf(note)!;
  assert.equal(yaml, "type: Meeting\nwith: Ann");
  assert.equal(
    withFrontmatter(note, setProperty(yaml, "with", "Ben")),
    "---\r\ntype: Meeting\r\nwith: Ben\r\n---\r\nBody\r\n",
  );
});

test("one value changed keeps the others, and links as written", () => {
  const row = (yaml: string) => readProperties(yaml)!.find(p => p.key === "with");
  const two = row('with:\n  - "[[Ann Vos|Ann]]"\n  - "[[People/Ben]]"\n  - Kim');
  assert.deepEqual(withValue(two, "Ben", "Cleo")?.value, ["[[Ann Vos|Ann]]", "[[Cleo]]", "Kim"]);
  assert.deepEqual(withValue(two, "Kim", "Lou")?.value, ["[[Ann Vos|Ann]]", "[[People/Ben]]", "Lou"]);
  assert.deepEqual(withValue(two, "Kim", "Lou", true)?.value, ["[[Ann Vos|Ann]]", "[[People/Ben]]", "[[Lou]]"]);
  assert.equal(withValue(two, "Gone", "Lou"), null);
  assert.deepEqual(withLinks(two, ["Ann Vos", "Kim", "Lou"])?.value, ["[[Ann Vos|Ann]]", "Kim", "[[Lou]]"]);
  // one value stays one, a list stays a list
  assert.equal(withValue(row("with: Active"), "Active", "Paused")?.value, "Paused");
  assert.equal(withValue(row("with: 5.0"), "5.0", "6")?.value, "6");
  assert.equal(withValue(row("with: Active"), "Active", "")?.value, null);
  assert.deepEqual(withValue(row("with: [Ann]"), "Ann", "Ben")?.value, ["Ben"]);
  assert.equal(withValue(undefined, "", "Ann", true)?.value, "[[Ann]]");
  assert.equal(withLinks(row('with: "[[Ann|A]]"'), [])?.value, null);
  // links without quotes, which YAML reads as nested lists
  assert.deepEqual(withLinks(row("with: [[Ann]]"), ["Ann", "Ben"])?.value, ["[[Ann]]", "[[Ben]]"]);
  assert.deepEqual(withValue(row("with:\n  - [[Ann]]\n  - [[Vos, Ben]]"), "Ann", "Kim")?.value, [
    "[[Kim]]",
    "[[Vos, Ben]]",
  ]);
  assert.deepEqual(withValue(row("with: [[Ann]], [[Ben]]"), "Ann", "Kim")?.value, ["[[Kim]]", "[[Ben]]"]);
  // more than values: left alone
  assert.equal(withValue(row('with: "[[Ann]] after lunch"'), "Ann", "Kim"), null);
  assert.equal(withLinks(row("with:\n  a: b"), ["Ann"]), null);
});
